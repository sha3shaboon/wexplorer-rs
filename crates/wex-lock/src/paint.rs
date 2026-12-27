//! Drawing the lock screen: a deep accent-tinted curtain with the clock,
//! the date, waiting notifications (app and count), what's playing and
//! the status corner; over it, the sign-in card.

use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};

use wex_core::i18n::tr;
use wex_core::lock::{self, Net, Stage};
use wex_core::{symbols, Color, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use crate::app::{App, Backend, Hit};

fn t(app: &App, size: f32, w: Weight) -> TextStyle {
    TextStyle::new(&app.theme.font_family, size).weight(w)
}

fn sym(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT, size).align(Align::Center)
}

fn s(c: char) -> String {
    c.to_string()
}

pub fn paint(app: &mut App) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(app.hwnd, &mut ps);
        let _ = EndPaint(app.hwnd, &ps);
    }
    let mut surface = app.surface.clone();
    let r = surface.draw(|p| draw(p, app));
    app.paints += 1;
    if let Err(e) = r {
        crate::log(&format!("paint failed: {e}"));
    }
}

fn battery_symbol(pct: u8, charging: bool) -> char {
    if charging {
        return symbols::BATTERY_CHARGING_FULL;
    }
    match pct {
        0..=10 => symbols::BATTERY_ALERT,
        11..=30 => symbols::BATTERY_2_BAR,
        31..=60 => symbols::BATTERY_4_BAR,
        61..=90 => symbols::BATTERY_6_BAR,
        _ => symbols::BATTERY_FULL,
    }
}

fn draw(p: &mut Painter, app: &mut App) {
    let (w, h) = app.size();
    let tk = app.theme.tokens;
    let white = Color::WHITE;
    app.hits.clear();
    // The curtain: the accent deepened to near black, with two soft glows.
    let top = tk.accent.mix(Color::BLACK, 0.55);
    let bottom = tk.accent.mix(Color::BLACK, 0.92);
    p.fill_round_gradient(Rect::new(0.0, 0.0, w, h), 0.0, 0.0, h, top, bottom);
    p.fill_circle(w * 0.82, h * 0.12, h * 0.38, tk.accent.mix(white, 0.2).with_alpha(0.10));
    p.fill_circle(w * 0.12, h * 0.95, h * 0.42, tk.accent.with_alpha(0.08));

    let l = app.layout();
    let curtain = app.stage == Stage::Curtain;
    let lift = if curtain { app.swipe.map(|(a, b)| (a - b).max(0.0)).unwrap_or(0.0) } else { 0.0 };
    let fade = if curtain { 1.0 - (lift / (h * 0.5)).min(0.7) } else { 0.45 };
    let up = |r: Rect| Rect::new(r.x, r.y - lift, r.w, r.h);

    // The clock and the date.
    let clock = up(l.clock);
    p.text(&app.time, clock, &t(app, (clock.h * 0.8).round(), Weight::Light).align(Align::Center), white.with_alpha(0.96 * fade));
    p.text(&app.date, up(l.date), &t(app, 20.0, Weight::Normal).align(Align::Center), white.with_alpha(0.85 * fade));

    if curtain {
        // Waiting notifications: the app and how many, nothing more.
        if app.lock.notifications {
            let (apps, more) = lock::summarize(&app.notices, 4);
            let mut labels: Vec<String> = apps.iter().map(|a| a.label()).collect();
            labels.extend(lock::more_label(more));
            for (r, label) in l.notices.iter().zip(labels) {
                let r = up(*r);
                p.fill_round(r, r.h / 2.0, white.with_alpha(0.10 * fade));
                p.text(&s(symbols::NOTIFICATIONS), Rect::new(r.x + 10.0, r.y, 22.0, r.h), &sym(15.0), white.with_alpha(0.8 * fade));
                p.text(&label, Rect::new(r.x + 38.0, r.y, r.w - 50.0, r.h), &t(app, 14.0, Weight::Medium), white.with_alpha(0.92 * fade));
            }
        }
        // What's playing.
        if let (Some(m), Some(r)) = (app.media.clone(), l.media) {
            let r = up(r);
            p.fill_round(r, 16.0, white.with_alpha(0.10 * fade));
            p.text(&s(symbols::MUSIC_NOTE), Rect::new(r.x + 12.0, r.y + 18.0, 28.0, 28.0), &sym(20.0), white.with_alpha(0.8 * fade));
            let text_w = r.w - 52.0 - 3.0 * 40.0 - 12.0;
            p.text(&m.title, Rect::new(r.x + 48.0, r.y + 16.0, text_w, 22.0), &t(app, 15.0, Weight::SemiBold), white.with_alpha(fade));
            p.text(&m.artist, Rect::new(r.x + 48.0, r.y + 40.0, text_w, 20.0), &t(app, 13.0, Weight::Normal), white.with_alpha(0.7 * fade));
            let buttons = [
                (Hit::Prev, symbols::SKIP_PREVIOUS, m.can_prev, tr("Previous")),
                (
                    Hit::Play,
                    if m.playing { symbols::PAUSE } else { symbols::PLAY_ARROW },
                    true,
                    if m.playing { tr("Pause") } else { tr("Play") },
                ),
                (Hit::Next, symbols::SKIP_NEXT, m.can_next, tr("Next")),
            ];
            for (i, (hit, glyph, on, name)) in buttons.into_iter().enumerate() {
                let b = Rect::new(r.right() - 12.0 - (3 - i) as f32 * 40.0, r.y + (r.h - 36.0) / 2.0, 36.0, 36.0);
                if app.hover == hit && on {
                    p.fill_round(b, 18.0, white.with_alpha(0.14));
                }
                p.text(&s(glyph), b, &sym(22.0), white.with_alpha(if on { 0.95 } else { 0.35 } * fade));
                if on {
                    app.hits.push((b, hit, name));
                }
            }
        }
        // How to sign in.
        p.text(
            tr("Press a key, click or swipe up to sign in"),
            up(l.hint),
            &t(app, 14.0, Weight::Normal).align(Align::Center),
            white.with_alpha(0.7 * fade),
        );
    }

    // Battery and network.
    if let Some(r) = l.status {
        let st = app.status;
        let mut x = r.right();
        let net = match st.net {
            Net::Internet => symbols::WIFI,
            Net::Local => symbols::WIFI_1_BAR,
            Net::Offline => symbols::WIFI_OFF,
        };
        x -= 28.0;
        p.text(&s(net), Rect::new(x, r.y, 28.0, r.h), &sym(18.0), white.with_alpha(0.9));
        if let Some((pct, charging)) = st.battery {
            let label = format!("{pct}%");
            let tw = p.gfx.measure(&label, &t(app, 14.0, Weight::Normal)).0;
            x -= tw + 12.0;
            p.text(&label, Rect::new(x, r.y, tw + 4.0, r.h), &t(app, 14.0, Weight::Normal), white.with_alpha(0.9));
            x -= 26.0;
            p.text(&s(battery_symbol(pct, charging)), Rect::new(x, r.y, 26.0, r.h), &sym(18.0), white.with_alpha(0.9));
        }
    }

    // The sign-in card.
    if !curtain {
        draw_card(p, app, l.card);
    }

    // The preview says what it is, so nobody thinks the PC is locked.
    if app.backend == Backend::Preview {
        let r = Rect::new((w - 420.0) / 2.0, 16.0, 420.0, 28.0);
        p.fill_round(r, 14.0, Color::BLACK.with_alpha(0.35));
        p.text(
            tr("Preview: nothing is locked, and no password is checked. Esc closes it."),
            r.inset(12.0, 0.0),
            &t(app, 12.0, Weight::Normal).align(Align::Center),
            white.with_alpha(0.85),
        );
    }
}

fn draw_card(p: &mut Painter, app: &mut App, card: Rect) {
    let tk = app.theme.tokens;
    let white = Color::WHITE;
    let cx = card.x + card.w / 2.0;
    // The account: a round badge with its first letter, and its name.
    p.fill_circle(cx, card.y + 36.0, 36.0, tk.accent);
    let initial = app.user.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    if initial.is_empty() {
        p.text(&s(symbols::PERSON), Rect::new(cx - 36.0, card.y, 72.0, 72.0), &sym(34.0), tk.text_on_accent);
    } else {
        p.text(&initial, Rect::new(cx - 36.0, card.y, 72.0, 72.0), &t(app, 30.0, Weight::SemiBold).align(Align::Center), tk.text_on_accent);
    }
    let name = if app.user.is_empty() { tr("Sign in") } else { app.user.as_str() };
    let name = name.to_owned();
    p.text(&name, Rect::new(card.x, card.y + 82.0, card.w, 30.0), &t(app, 20.0, Weight::SemiBold).align(Align::Center), white);

    let y = card.y + 128.0;
    match app.stage {
        Stage::Password { failure, busy } => {
            let field = Rect::new(card.x + 16.0, y, card.w - 32.0, 40.0);
            p.fill_round(field, 8.0, white.with_alpha(if app.hover == Hit::Field { 0.16 } else { 0.12 }));
            p.stroke_round(field.inset(0.5, 0.5), 7.5, tk.accent.mix(white, 0.3), 1.0);
            let submit = Rect::new(field.right() - 38.0, field.y + 4.0, 32.0, 32.0);
            let text_r = Rect::new(field.x, field.y, field.w - 40.0, field.h);
            let theme = app.theme.clone();
            let caret = app.caret_on && !busy;
            app.password.paint_text(p, text_r, &theme, true, caret);
            app.hits.push((text_r, Hit::Field, tr("Password")));
            if app.hover == Hit::Submit {
                p.fill_round(submit, 6.0, white.with_alpha(0.14));
            }
            // An arrow that points the way you read.
            p.upright(submit, |p| p.text(&s(symbols::ARROW_FORWARD), submit, &sym(20.0), white));
            app.hits.push((submit, Hit::Submit, tr("Sign in")));
            let line = Rect::new(card.x, field.bottom() + 8.0, card.w, 22.0);
            if busy {
                p.text(tr("Signing in\u{2026}"), line, &t(app, 13.0, Weight::Normal).align(Align::Center), white.with_alpha(0.8));
            } else if let Some(f) = failure {
                p.text(f.message(), line, &t(app, 13.0, Weight::Normal).align(Align::Center), Color::rgba(1.0, 0.72, 0.72, 1.0));
            }
        }
        Stage::Windows(_) | Stage::Curtain => {}
    }
    if let Some(note) = app.note {
        p.text(note, Rect::new(card.x, y + 8.0, card.w, 24.0), &t(app, 14.0, Weight::Normal).align(Align::Center), white.with_alpha(0.85));
    }

    // PIN and Windows' own sign-in options, always one tap away.
    let row_y = y + 82.0;
    let mut links: Vec<(Hit, &'static str)> = Vec::new();
    if app.account.has_pin && matches!(app.stage, Stage::Password { .. }) {
        links.push((Hit::Pin, tr("PIN")));
    }
    links.push((Hit::Options, tr("Sign-in options")));
    links.push((Hit::Back, tr("Back")));
    let style = t(app, 13.0, Weight::Medium).align(Align::Center);
    let widths: Vec<f32> = links.iter().map(|(_, l)| p.gfx.measure(l, &style).0 + 24.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0 * (links.len() as f32 - 1.0);
    let mut x = cx - total / 2.0;
    for ((hit, label), lw) in links.into_iter().zip(widths) {
        let r = Rect::new(x, row_y, lw, 30.0);
        p.fill_round(r, 15.0, white.with_alpha(if app.hover == hit { 0.18 } else { 0.10 }));
        p.text(label, r, &style, white.with_alpha(0.92));
        app.hits.push((r, hit, label));
        x += lw + 8.0;
    }
}
