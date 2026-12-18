//! The weather on the taskbar and the desktop: fetched from Open-Meteo on a
//! worker thread (see `wex_core::weather` for what is asked and how it is
//! read), every `weather.refresh_minutes`.
//!
//! Where: the config's coordinates, else its city (looked up once), else
//! Windows' location when location services allow it.

use std::time::Instant;

use wex_core::weather::{self, Forecast, Units, WeatherConfig};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer, WM_APP};

use super::log;
use super::shell::Shell;

/// A place: latitude, longitude and its name (empty when not looked up by name).
pub type Place = (f64, f64, String);

pub const WM_WEX_WEATHER: u32 = WM_APP + 29;
pub const TIMER_WEATHER: usize = 13;

/// What the taskbar and the desktop know about the weather.
#[derive(Default)]
pub struct WeatherState {
    pub forecast: Option<Forecast>,
    /// The place it is for (found from the city or Windows' location).
    pub place: Option<Place>,
    pub error: Option<String>,
    pub fetched: Option<Instant>,
    generation: u64,
    busy: bool,
    /// The settings the place was found with.
    asked: Option<WeatherConfig>,
}

pub struct Fetched {
    generation: u64,
    place: Option<Place>,
    result: Result<Forecast, String>,
}

/// GET https://host/path; the body as text.
fn get(host: &str, path: &str) -> Result<String, String> {
    unsafe {
        let session = WinHttpOpen(&HSTRING::from("wexplorer"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err(format!("WinHttpOpen: {}", windows::core::Error::from_thread()));
        }
        struct Handle(*mut core::ffi::c_void);
        impl Drop for Handle {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        let _ = WinHttpCloseHandle(self.0);
                    }
                }
            }
        }
        let session = Handle(session);
        let _ = WinHttpSetTimeouts(session.0, 8000, 8000, 10000, 10000);
        let conn = Handle(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if conn.0.is_null() {
            return Err(format!("connect to {host}: {}", windows::core::Error::from_thread()));
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            &HSTRING::from("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err(format!("request: {}", windows::core::Error::from_thread()));
        }
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).map_err(|e| format!("send to {host}: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("answer from {host}: {e}"))?;
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut size,
            std::ptr::null_mut(),
        );
        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail).map_err(|e| format!("read: {e}"))?;
            if avail == 0 {
                break;
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(req.0, body[start..].as_mut_ptr() as *mut _, avail, &mut read).map_err(|e| format!("read: {e}"))?;
            body.truncate(start + read as usize);
            if body.len() > 4 << 20 {
                return Err("answer too large".into());
            }
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        if status != 200 {
            return Err(format!("{host} answered {status}"));
        }
        Ok(text)
    }
}

/// Windows' idea of where we are (location services must allow it).
fn windows_location() -> Result<(f64, f64), String> {
    use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};
    let access = Geolocator::RequestAccessAsync().and_then(|a| a.join()).map_err(|e| format!("location: {e}"))?;
    if access != GeolocationAccessStatus::Allowed {
        return Err("location services are off (set weather.city in the config)".into());
    }
    let g = Geolocator::new().map_err(|e| e.to_string())?;
    let age = windows::Foundation::TimeSpan { duration: 30 * 60 * 10_000_000 };
    let wait = windows::Foundation::TimeSpan { duration: 10 * 10_000_000 };
    let pos = g.GetGeopositionAsyncWithAgeAndTimeout(age, wait).and_then(|p| p.join()).map_err(|e| format!("location: {e}"))?;
    let p = pos.Coordinate().and_then(|c| c.Point()).and_then(|p| p.Position()).map_err(|e| e.to_string())?;
    Ok((p.Latitude, p.Longitude))
}

/// Find the place (unless known) and fetch its forecast.
fn fetch(cfg: &WeatherConfig, known: Option<Place>) -> (Option<Place>, Result<Forecast, String>) {
    let place = match known {
        Some(p) => Ok(p),
        None => match cfg.coordinates() {
            Some((a, b)) => Ok((a, b, String::new())),
            None if !cfg.city.trim().is_empty() => get(weather::GEO_HOST, &weather::geocode_path(&cfg.city)).and_then(|j| {
                weather::parse_places(&j, &cfg.city)
                    .map(|p| (p.latitude, p.longitude, p.name))
                    .ok_or_else(|| format!("no place called \"{}\"", cfg.city))
            }),
            None => windows_location().map(|(a, b)| (a, b, String::new())),
        },
    };
    match place {
        Ok(p) => {
            let r = get(weather::HOST, &weather::forecast_path(p.0, p.1, cfg.units)).and_then(|j| weather::parse_forecast(&j, cfg.units));
            (Some(p), r)
        }
        Err(e) => (None, Err(e)),
    }
}

impl Shell {
    /// Start (or restart, after a config change) the weather updates.
    pub fn weather_config_changed(&mut self) {
        let cfg = self.cfg.weather.clone();
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_WEATHER);
        }
        if !cfg.enabled {
            self.weather = WeatherState::default();
            self.taskbar.invalidate();
            return;
        }
        if self.weather.asked.as_ref().is_some_and(|a| a.city != cfg.city || a.coordinates() != cfg.coordinates() || a.units != cfg.units) {
            // Somewhere else: find the place again.
            self.weather.place = None;
            self.weather.forecast = None;
        }
        let ms = cfg.refresh_minutes.clamp(5, 24 * 60) * 60 * 1000;
        unsafe {
            SetTimer(Some(self.controller), TIMER_WEATHER, ms, None);
        }
        if self.weather.asked.as_ref() != Some(&cfg) || self.weather.forecast.is_none() {
            self.refresh_weather();
        }
    }

    pub fn refresh_weather(&mut self) {
        let cfg = self.cfg.weather.clone();
        if !cfg.enabled || self.weather.busy {
            return;
        }
        self.weather.generation += 1;
        self.weather.busy = true;
        self.weather.asked = Some(cfg.clone());
        let known = self.weather.place.clone();
        let generation = self.weather.generation;
        let to = self.controller.0 as isize;
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let (place, result) = fetch(&cfg, known);
            match &result {
                Ok(f) => log::info(&format!(
                    "weather: {} {} ({}) in {:.0} ms",
                    f.degrees(),
                    f.word(),
                    f.outlook(),
                    t0.elapsed().as_secs_f64() * 1000.0
                )),
                Err(e) => log::warn(&format!("weather: {e}")),
            }
            let msg = Box::into_raw(Box::new(Fetched { generation, place, result }));
            unsafe {
                if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_WEATHER, WPARAM(0), LPARAM(msg as isize)).is_err() {
                    drop(Box::from_raw(msg));
                }
            }
        });
    }

    pub fn weather_fetched(&mut self, f: Fetched) {
        if f.generation != self.weather.generation {
            return;
        }
        self.weather.busy = false;
        if f.place.is_some() {
            self.weather.place = f.place;
        }
        match f.result {
            Ok(forecast) => {
                self.weather.forecast = Some(forecast);
                self.weather.error = None;
                self.weather.fetched = Some(Instant::now());
            }
            // Keep showing the last forecast through a hiccup.
            Err(e) => self.weather.error = Some(e),
        }
        self.taskbar.invalidate();
        self.weather_changed_desktop();
    }

    /// The two lines the taskbar shows, if there is weather to show.
    pub fn weather_lines(&self) -> Option<(String, String, char)> {
        if !self.cfg.weather.enabled {
            return None;
        }
        let f = self.weather.forecast.as_ref()?;
        Some((format!("{} {}", f.degrees(), f.word()), f.outlook(), f.symbol()))
    }

    /// The weather's tooltip.
    pub fn weather_tip(&self) -> String {
        match (&self.weather.forecast, &self.weather.place) {
            (Some(f), place) => {
                let at = place.as_ref().map(|p| p.2.as_str()).filter(|n| !n.is_empty()).map(|n| format!(" in {n}")).unwrap_or_default();
                let unit = if f.units == Units::Fahrenheit { "°F" } else { "°C" };
                format!("{}{at}, {}{unit}\n{}\n{}", f.word(), f.degrees().trim_end_matches('°'), f.outlook(), f.range())
            }
            (None, _) => self.weather.error.clone().unwrap_or_else(|| "Fetching the weather…".into()),
        }
    }
}

impl Shell {
    /// The desktop shows the weather too: redraw it.
    fn weather_changed_desktop(&mut self) {
        if let Some(d) = &self.desktop {
            super::shell::invalidate(d.hwnd);
        }
    }
}

impl Shell {
    /// The weather pill's menu: the forecast, refresh, and where to set the place.
    pub fn open_weather_menu(&mut self) {
        let items = self.weather_menu_items();
        let Some(r) = self.taskbar.last_layout.as_ref().and_then(|l| l.weather) else { return };
        let r = self.taskbar.to_screen(r);
        let top = self.cfg.taskbar.position == wex_core::config::Edge::Top;
        let (at, kind) =
            if top { ((r.left, r.bottom), super::popup::AnchorKind::Below) } else { ((r.left, r.top), super::popup::AnchorKind::Above) };
        self.show_menu(super::popup::Purpose::Taskbar, items, at, kind);
    }

    /// The weather menu under a point (the desktop's weather chip).
    pub fn open_weather_menu_at(&mut self, at: (i32, i32)) {
        let items = self.weather_menu_items();
        self.show_menu(super::popup::Purpose::Desktop, items, at, super::popup::AnchorKind::Below);
    }

    fn weather_menu_items(&self) -> Vec<wex_core::menu::MenuItem> {
        use super::popup::ids::*;
        use wex_core::menu::MenuItem;
        let mut items = Vec::new();
        for line in self.weather_tip().lines() {
            items.push(MenuItem::action(0, line.replace('&', "&&")).enabled(false));
        }
        items.push(MenuItem::Separator);
        items.push(MenuItem::action(WEATHER_REFRESH, "&Refresh"));
        items.push(MenuItem::action(EDIT_CONFIG, "Set the &place ([weather] in the configuration)"));
        items
    }
}
