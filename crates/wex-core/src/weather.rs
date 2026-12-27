//! Weather for the taskbar and the desktop: what to ask Open-Meteo
//! (free, no key) and how to read and describe its answer.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    #[default]
    Celsius,
    Fahrenheit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    /// Show the weather (it is fetched from api.open-meteo.com).
    pub enabled: bool,
    /// Where: a city name ("Lisbon", "Paris, France"), looked up once...
    pub city: String,
    /// ...or exact coordinates, which win. With neither, Windows' location
    /// is used when location services allow it.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub units: Units,
    /// Minutes between updates.
    pub refresh_minutes: u32,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self { enabled: true, city: String::new(), latitude: None, longitude: None, units: Units::Celsius, refresh_minutes: 30 }
    }
}

impl WeatherConfig {
    pub fn coordinates(&self) -> Option<(f64, f64)> {
        match (self.latitude, self.longitude) {
            (Some(a), Some(b)) if (-90.0..=90.0).contains(&a) && (-180.0..=180.0).contains(&b) => Some((a, b)),
            _ => None,
        }
    }
}

pub const HOST: &str = "api.open-meteo.com";
pub const GEO_HOST: &str = "geocoding-api.open-meteo.com";

/// The path (and query) of the forecast for a place.
pub fn forecast_path(lat: f64, lon: f64, units: Units) -> String {
    let unit = match units {
        Units::Celsius => "celsius",
        Units::Fahrenheit => "fahrenheit",
    };
    format!(
        "/v1/forecast?latitude={lat:.3}&longitude={lon:.3}&current=temperature_2m,weather_code,is_day\
         &hourly=weather_code&daily=temperature_2m_max,temperature_2m_min,sunset\
         &temperature_unit={unit}&timezone=auto&forecast_days=2"
    )
}

/// The path of a city lookup.
pub fn geocode_path(city: &str) -> String {
    // The first part names the city; "Paris, France" keeps "France" to pick among results.
    let name = city.split(',').next().unwrap_or(city).trim();
    format!("/v1/search?name={}&count=10&language=en&format=json", encode(name))
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A place a city lookup found.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// The best match for `city` in a geocoding answer ("Paris, France"
/// prefers the result in France).
pub fn parse_places(json: &str, city: &str) -> Option<Place> {
    #[derive(Deserialize)]
    struct R {
        #[serde(default)]
        results: Vec<P>,
    }
    #[derive(Deserialize)]
    struct P {
        name: String,
        latitude: f64,
        longitude: f64,
        #[serde(default)]
        country: String,
        #[serde(default)]
        admin1: String,
    }
    let r: R = serde_json::from_str(json).ok()?;
    let hint = city.split_once(',').map(|(_, h)| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty());
    let pick = match &hint {
        Some(h) => r
            .results
            .iter()
            .find(|p| p.country.to_ascii_lowercase().contains(h.as_str()) || p.admin1.to_ascii_lowercase().contains(h.as_str()))
            .or(r.results.first()),
        None => r.results.first(),
    }?;
    Some(Place { name: pick.name.clone(), latitude: pick.latitude, longitude: pick.longitude })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    pub temperature: f32,
    pub code: u8,
    pub is_day: bool,
    pub high: f32,
    pub low: f32,
    pub units: Units,
    /// Local time of the reading, "YYYY-MM-DDTHH:MM".
    pub time: String,
    /// Hourly codes from midnight today, local time.
    pub hourly: Vec<u8>,
    /// Today's sunset hour (local), if given.
    pub sunset_hour: Option<u32>,
}

pub fn parse_forecast(json: &str, units: Units) -> Result<Forecast, String> {
    #[derive(Deserialize)]
    struct R {
        current: Current,
        #[serde(default)]
        hourly: Option<Hourly>,
        #[serde(default)]
        daily: Option<Daily>,
    }
    #[derive(Deserialize)]
    struct Current {
        time: String,
        temperature_2m: f32,
        weather_code: f32,
        #[serde(default)]
        is_day: Option<f32>,
    }
    #[derive(Deserialize)]
    struct Hourly {
        weather_code: Vec<Option<f32>>,
    }
    #[derive(Deserialize)]
    struct Daily {
        temperature_2m_max: Vec<Option<f32>>,
        temperature_2m_min: Vec<Option<f32>>,
        #[serde(default)]
        sunset: Vec<Option<String>>,
    }
    let r: R = serde_json::from_str(json).map_err(|e| format!("unexpected forecast: {e}"))?;
    let c = r.current;
    let first = |v: Option<&Vec<Option<f32>>>| v.and_then(|v| v.first().copied().flatten());
    let daily = r.daily.as_ref();
    Ok(Forecast {
        temperature: c.temperature_2m,
        code: c.weather_code.max(0.0) as u8,
        is_day: c.is_day.map(|d| d >= 0.5).unwrap_or(true),
        high: first(daily.map(|d| &d.temperature_2m_max)).unwrap_or(c.temperature_2m),
        low: first(daily.map(|d| &d.temperature_2m_min)).unwrap_or(c.temperature_2m),
        units,
        time: c.time,
        hourly: r.hourly.map(|h| h.weather_code.iter().map(|c| c.unwrap_or(0.0).max(0.0) as u8).collect()).unwrap_or_default(),
        sunset_hour: daily.and_then(|d| d.sunset.first().cloned().flatten()).and_then(|s| hour_of(&s)),
    })
}

/// The hour of a local "YYYY-MM-DDTHH:MM" time.
pub fn hour_of(time: &str) -> Option<u32> {
    time.split('T').nth(1)?.get(..2)?.parse().ok()
}

/// Kinds of weather, from WMO codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
}

pub fn sky(code: u8) -> Sky {
    match code {
        0 | 1 => Sky::Clear,
        2 => Sky::PartlyCloudy,
        3 => Sky::Cloudy,
        45 | 48 => Sky::Fog,
        51..=57 => Sky::Drizzle,
        61..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95..=99 => Sky::Storm,
        _ => Sky::Cloudy,
    }
}

impl Sky {
    /// A word for the sky, for "24° Sunny".
    pub fn word(self, day: bool) -> &'static str {
        match self {
            Sky::Clear if day => crate::i18n::tr("Sunny"),
            Sky::Clear => crate::i18n::tr("Clear"),
            Sky::PartlyCloudy => crate::i18n::tr("Partly cloudy"),
            Sky::Cloudy => crate::i18n::tr("Cloudy"),
            Sky::Fog => crate::i18n::tr("Foggy"),
            Sky::Drizzle => crate::i18n::tr("Drizzle"),
            Sky::Rain => crate::i18n::tr("Rain"),
            Sky::Snow => crate::i18n::tr("Snow"),
            Sky::Storm => crate::i18n::tr("Storms"),
        }
    }

    pub fn symbol(self, day: bool) -> char {
        use crate::symbols::*;
        match self {
            Sky::Clear if day => SUNNY,
            Sky::Clear => CLEAR_NIGHT,
            Sky::PartlyCloudy if day => PARTLY_CLOUDY_DAY,
            Sky::PartlyCloudy => NIGHTS_STAY,
            Sky::Cloudy => CLOUD,
            Sky::Fog => FOGGY,
            Sky::Drizzle | Sky::Rain => RAINY,
            Sky::Snow => WEATHER_SNOWY,
            Sky::Storm => THUNDERSTORM,
        }
    }

    /// Wet or rough weather (worth a warning in the outlook).
    fn wet(self) -> bool {
        matches!(self, Sky::Drizzle | Sky::Rain | Sky::Snow | Sky::Storm)
    }
}

fn part_of_day(hour: u32) -> &'static str {
    match hour {
        0..=11 => "noon",
        12..=16 => "evening",
        17..=20 => "night",
        _ => "tomorrow",
    }
}

fn clock(hour: u32) -> String {
    match hour % 24 {
        0 => "midnight".into(),
        12 => "noon".into(),
        h if h < 12 => format!("{h} AM"),
        h => format!("{} PM", h - 12),
    }
}

impl Forecast {
    pub fn sky(&self) -> Sky {
        sky(self.code)
    }

    /// "24°"
    pub fn degrees(&self) -> String {
        format!("{}°", self.temperature.round() as i32)
    }

    /// "Sunny"
    pub fn word(&self) -> &'static str {
        self.sky().word(self.is_day)
    }

    pub fn symbol(&self) -> char {
        self.sky().symbol(self.is_day)
    }

    /// How the next hours look: "Clear until evening", "Rain from 3 PM",
    /// "Cloudy for the rest of the day", or the day's range.
    pub fn outlook(&self) -> String {
        let Some(now) = hour_of(&self.time) else { return self.range() };
        let now = now as usize;
        let ahead: Vec<Sky> = self.hourly.iter().skip(now + 1).take(12).map(|&c| sky(c)).collect();
        if ahead.is_empty() {
            return self.range();
        }
        let here = self.sky();
        let here_wet = here.wet();
        match ahead.iter().position(|s| s.wet() != here_wet) {
            Some(i) => {
                let at = (now + 1 + i) as u32;
                if here_wet {
                    format!("{} until {}", here.word(self.is_day), clock(at))
                } else if i >= 3 {
                    format!("{} until {}", if here == Sky::Clear { "Clear" } else { here.word(true) }, part_of_day(at))
                } else {
                    format!("{} from {}", ahead[i].word(true), clock(at))
                }
            }
            None if here_wet => format!("{} for the rest of the day", here.word(self.is_day)),
            None => self.range(),
        }
    }

    /// "H 26° · L 14°"
    pub fn range(&self) -> String {
        format!("H {}° · L {}°", self.high.round() as i32, self.low.round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"latitude":38.72,"longitude":-9.14,"timezone":"Europe/Lisbon",
        "current":{"time":"2026-11-16T10:15","interval":900,"temperature_2m":23.6,"weather_code":0,"is_day":1},
        "hourly":{"time":[],"weather_code":[0,0,0,0,0,0,0,0,0,0,0,0,1,1,1,2,2,3,61,61,63,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3]},
        "daily":{"time":["2026-11-16","2026-11-17"],"temperature_2m_max":[25.9,21.0],"temperature_2m_min":[14.2,12.1],"sunset":["2026-11-16T17:22","2026-11-17T17:21"]}}"#;

    #[test]
    fn reads_and_describes_a_forecast() {
        let f = parse_forecast(SAMPLE, Units::Celsius).unwrap();
        assert_eq!(f.degrees(), "24°");
        assert_eq!(f.word(), "Sunny");
        assert_eq!(f.symbol(), crate::symbols::SUNNY);
        assert_eq!((f.high.round(), f.low.round()), (26.0, 14.0));
        assert_eq!(f.sunset_hour, Some(17));
        // Dry until rain at 6 PM, eight hours away.
        assert_eq!(f.outlook(), "Clear until night");
        assert_eq!(f.range(), "H 26° · L 14°");
    }

    #[test]
    fn outlooks_warn_of_rain_and_say_when_it_stops() {
        let mut f = parse_forecast(SAMPLE, Units::Celsius).unwrap();
        f.time = "2026-11-16T16:00".into();
        f.code = 3;
        assert_eq!(f.outlook(), "Rain from 6 PM");
        f.time = "2026-11-16T18:00".into();
        f.code = 61;
        assert_eq!(f.outlook(), "Rain until 9 PM");
        f.hourly = vec![61; 48];
        assert_eq!(f.outlook(), "Rain for the rest of the day");
        assert!(parse_forecast("{}", Units::Celsius).is_err());
    }

    #[test]
    fn places_and_paths() {
        let json = r#"{"results":[{"name":"Paris","latitude":33.66,"longitude":-95.55,"country":"United States","admin1":"Texas"},
                                  {"name":"Paris","latitude":48.85,"longitude":2.35,"country":"France","admin1":"Île-de-France"}]}"#;
        assert_eq!(parse_places(json, "Paris, France").unwrap().latitude, 48.85);
        assert_eq!(parse_places(json, "Paris").unwrap().latitude, 33.66);
        assert!(parse_places(r#"{}"#, "Nowhere").is_none());
        assert_eq!(geocode_path("São Paulo, Brazil"), "/v1/search?name=S%C3%A3o%20Paulo&count=10&language=en&format=json");
        assert!(forecast_path(48.853, 2.35, Units::Fahrenheit).contains("latitude=48.853&longitude=2.350"));
        assert!(forecast_path(0.0, 0.0, Units::Fahrenheit).contains("temperature_unit=fahrenheit"));
        let c = WeatherConfig { latitude: Some(91.0), longitude: Some(0.0), ..Default::default() };
        assert_eq!(c.coordinates(), None);
    }
}
