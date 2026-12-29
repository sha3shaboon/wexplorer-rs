//! Drawing the lock screen in the desktop's own look: its wallpaper, the
//! colour picked from it, and glass islands like its widgets. The curtain
//! shows the clock, the date, waiting notifications (app and count),
//! what's playing and the status corner; the sign-in blurs the picture
//! into glass, with the sign-in card on it.

use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};

use wex_core::design::Tokens;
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

/// An island like the desktop's widgets: glass over the blurred picture,
/// a soft shadow, a hairline rim lit at the top; faded in with `a`.
fn island(p: &mut Painter, r: Rect, radius: f32, tk: &Tokens, a: f32) {
    if a <= 0.01 {
        return;
    }
    let draw = |p: &mut Painter| {
        if !tk.high_contrast {
            wex_win::calm::shadow(p, r, radius, tk.dark, 1.0);
        }
        p.glass(r, radius, tk.flyout, tk.rim, tk.stroke, tk.sheen);
    };
    if a >= 0.999 {
        draw(p);
    } else if p.push_round_clip(r.inset(-24.0, -24.0), 0.0, a) {
        draw(p);
        p.pop_layer();
    }
}

thread_local! {
    /// Text drawn now sits on the light, blurred sign-in backdrop.
    static SOFT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Text straight on the picture: white over a soft drop, as the desktop's
/// clock is (high contrast: the theme's text, no drop).
fn on_picture(p: &mut Painter, tk: &Tokens, text: &str, r: Rect, st: &TextStyle, a: f32, big: bool) {
    // Over the sharp picture: white with a shadow. Over the light, blurred
    // backdrop of the sign-in (light mode), faded white would vanish: the
    // theme's own text colour instead.
    let soft = SOFT.with(|c| c.get());
    let (fg, shade) = if tk.high_contrast {
        (tk.text, Color::TRANSPARENT)
    } else if soft {
        // The big, thin clock reads faintly in the theme's text colour on
        // a bright picture: nearer black and fully opaque there.
        let ink = if big && !tk.dark { tk.text.mix(Color::BLACK, 0.6).with_alpha(1.0) } else { tk.text };
        (ink, Color::TRANSPARENT)
    } else {
        (Color::WHITE, Color::BLACK.with_alpha(0.28))
    };
    let draw = |p: &mut Painter, s: &str, r: Rect, c: Color| {
        if big {
            p.big_text(s, r, st, c)
        } else {
            p.text(s, r, st, c)
        }
    };
    if shade.a > 0.0 {
        draw(p, text, Rect::new(r.x + 1.0, r.y + 2.0, r.w, r.h), shade.with_alpha(shade.a * a));
    }
    draw(p, text, r, fg.with_alpha(fg.a * a));
}

/// "12:13 AM" as the time and its AM/PM ("" for a 24-hour clock).
fn split_time(time: &str) -> (&str, &str) {
    match time.rsplit_once(' ') {
        Some((a, b)) if !b.is_empty() && b.chars().all(|ch| ch.is_alphabetic() || ch == '.') => (a, b),
        _ => (time, ""),
    }
}

fn draw(p: &mut Painter, app: &mut App) {
    let (w, h) = app.size();
    let tk = app.theme.tokens;
    let hc = tk.high_contrast;
    app.hits.clear();
    let full = Rect::new(0.0, 0.0, w, h);
    let l = app.layout();
    let curtain = app.stage == Stage::Curtain;
    let lift = if curtain { app.swipe.map(|(a, b)| (a - b).max(0.0)).unwrap_or(0.0) } else { 0.0 };
    let fade = if curtain { 1.0 - (lift / (h * 0.5)).min(0.7) } else { 0.45 };
    SOFT.with(|c| c.set(!curtain && !tk.dark && app.wallpaper.is_some()));
    let up = |r: Rect| Rect::new(r.x, r.y - lift, r.w, r.h);

    // The picture: sharp on the curtain, blurred into glass for the
    // sign-in (and more so the further the curtain is lifted).
    if hc {
        p.fill_rect(full, tk.base);
    } else if let Some(bmp) = app.wallpaper.clone() {
        let blur = if curtain { (lift / (h * 0.35)).min(1.0) } else { 1.0 };
        if blur < 1.0 {
            p.bitmap_cover(&bmp, full, 1.0);
        }
        if blur > 0.0 && p.push_round_clip(full, 0.0, blur) {
            if !p.backdrop(full, 0.0) {
                p.bitmap_cover(&bmp, full, 1.0);
            }
            p.pop_layer();
        }
        // A veil at the top and the bottom keeps white text readable on
        // any picture; the sign-in dims it a little more.
        let k = if curtain { 1.0 } else { 0.6 };
        p.fill_round_gradient(Rect::new(0.0, 0.0, w, h * 0.5), 0.0, 0.0, h * 0.5, Color::BLACK.with_alpha(0.30 * k), Color::TRANSPARENT);
        p.fill_round_gradient(
            Rect::new(0.0, h * 0.55, w, h * 0.45),
            0.0,
            h * 0.55,
            h,
            Color::TRANSPARENT,
            Color::BLACK.with_alpha(0.40 * k),
        );
        if !curtain {
            p.fill_rect(full, Color::BLACK.with_alpha(if tk.dark { 0.22 } else { 0.08 }));
        }
    } else {
        // No picture (yet): the desktop's colour, deepened.
        let top = tk.accent.mix(Color::BLACK, 0.45);
        let bottom = tk.accent.mix(Color::BLACK, 0.85);
        p.fill_round_gradient(full, 0.0, 0.0, h, top, bottom);
        p.fill_circle(w * 0.82, h * 0.12, h * 0.38, tk.accent.mix(Color::WHITE, 0.3).with_alpha(0.16));
        p.fill_circle(w * 0.12, h * 0.95, h * 0.42, tk.accent.with_alpha(0.14));
    }

    // The clock as the desktop draws it: light and big, AM/PM small beside it.
    let clock = up(l.clock);
    let size = (clock.h * 0.8).round();
    let big = t(app, size, Weight::Light);
    let (hm, suffix) = split_time(&app.time);
    let small = t(app, (size * 0.24).round(), Weight::Light);
    let hw = p.gfx.measure(hm, &big).0;
    let sw = if suffix.is_empty() { 0.0 } else { p.gfx.measure(suffix, &small).0 + size * 0.1 };
    let x0 = clock.x + (clock.w - hw - sw) / 2.0;
    on_picture(p, &tk, hm, Rect::new(x0, clock.y, hw + 4.0, clock.h), &big, 0.98 * fade, true);
    if !suffix.is_empty() {
        let sr = Rect::new(x0 + hw + size * 0.1, clock.y + clock.h * 0.5, sw + 8.0, clock.h * 0.4);
        on_picture(p, &tk, suffix, sr, &small, 0.92 * fade, false);
    }
    on_picture(p, &tk, &app.date, up(l.date), &t(app, 22.0, Weight::Normal).align(Align::Center), 0.95 * fade, false);

    if curtain {
        // Waiting notifications: the app and how many, nothing more.
        if app.lock.notifications {
            let (apps, more) = lock::summarize(&app.notices, 4);
            let mut labels: Vec<String> = apps.iter().map(|a| a.label()).collect();
            labels.extend(lock::more_label(more));
            for (r, label) in l.notices.iter().zip(labels) {
                let r = up(*r);
                island(p, r, r.h / 2.0, &tk, fade);
                p.text(&s(symbols::NOTIFICATIONS), Rect::new(r.x + 10.0, r.y, 22.0, r.h), &sym(15.0), tk.text_accent.with_alpha(fade));
                p.text(&label, Rect::new(r.x + 38.0, r.y, r.w - 50.0, r.h), &t(app, 14.0, Weight::Medium), tk.text.with_alpha(fade));
            }
        }
        // What's playing, on an island like the desktop's player.
        if let (Some(m), Some(r)) = (app.media.clone(), l.media) {
            let r = up(r);
            island(p, r, 20.0, &tk, fade);
            let art = Rect::new(r.x + 12.0, r.y + (r.h - 44.0) / 2.0, 44.0, 44.0);
            p.fill_round(art, 12.0, tk.accent.with_alpha(0.22 * fade));
            p.text(&s(symbols::MUSIC_NOTE), art, &sym(22.0), tk.text_accent.with_alpha(fade));
            let text_x = art.right() + 12.0;
            let text_w = r.right() - 12.0 - 3.0 * 40.0 - 8.0 - text_x;
            p.text(&m.title, Rect::new(text_x, r.y + 16.0, text_w, 22.0), &t(app, 15.0, Weight::SemiBold), tk.text.with_alpha(fade));
            p.text(
                &m.artist,
                Rect::new(text_x, r.y + 40.0, text_w, 20.0),
                &t(app, 13.0, Weight::Normal),
                tk.text_secondary.with_alpha(fade),
            );
            // Left to right even in a right-to-left language.
            let buttons = wex_core::i18n::transport_order(
                [
                    (Hit::Prev, symbols::SKIP_PREVIOUS, m.can_prev, tr("Previous")),
                    (
                        Hit::Play,
                        if m.playing { symbols::PAUSE } else { symbols::PLAY_ARROW },
                        true,
                        if m.playing { tr("Pause") } else { tr("Play") },
                    ),
                    (Hit::Next, symbols::SKIP_NEXT, m.can_next, tr("Next")),
                ],
                p.mirrored(),
            );
            for (i, (hit, glyph, on, name)) in buttons.into_iter().enumerate() {
                let b = Rect::new(r.right() - 12.0 - (3 - i) as f32 * 40.0, r.y + (r.h - 36.0) / 2.0, 36.0, 36.0);
                let (cx, cy) = (b.x + 18.0, b.y + 18.0);
                let fg = if hit == Hit::Play {
                    // Play stands out, in the desktop's colour.
                    let c = if app.hover == hit { tk.accent_hover } else { tk.accent };
                    p.fill_circle(cx, cy, 18.0, c.with_alpha(fade));
                    tk.text_on_accent
                } else {
                    if app.hover == hit && on {
                        p.fill_circle(cx, cy, 18.0, tk.subtle_hover);
                    }
                    tk.text
                };
                p.text(&s(glyph), b, &sym(22.0), fg.with_alpha(if on { 1.0 } else { 0.35 } * fade));
                if on {
                    app.hits.push((b, hit, name));
                }
            }
        }
        // How to sign in.
        let hint = up(l.hint);
        on_picture(p, &tk, &s(symbols::KEYBOARD_ARROW_UP), Rect::new(hint.x, hint.y - 22.0, hint.w, 22.0), &sym(20.0), 0.8 * fade, false);
        on_picture(
            p,
            &tk,
            tr("Press a key, click or swipe up to sign in"),
            hint,
            &t(app, 14.0, Weight::Normal).align(Align::Center),
            0.85 * fade,
            false,
        );
    }

    // Battery and network, on a small island.
    if let Some(r) = l.status {
        let st = app.status;
        let net = match st.net {
            Net::Internet => symbols::WIFI,
            Net::Local => symbols::WIFI_1_BAR,
            Net::Offline => symbols::WIFI_OFF,
        };
        let style = t(app, 14.0, Weight::Normal);
        let battery = st.battery.map(|(pct, charging)| {
            let label = format!("{pct}%");
            let tw = p.gfx.measure(&label, &style).0;
            (label, tw, battery_symbol(pct, charging))
        });
        let inner = 28.0 + battery.as_ref().map(|b| b.1 + 4.0 + 26.0 + 8.0).unwrap_or(0.0);
        let pill = Rect::new(r.right() - inner - 20.0, r.y - 2.0, inner + 20.0, r.h + 4.0);
        island(p, pill, pill.h / 2.0, &tk, 1.0);
        let mut x = pill.right() - 10.0 - 28.0;
        p.text(&s(net), Rect::new(x, r.y, 28.0, r.h), &sym(18.0), tk.text);
        if let Some((label, tw, glyph)) = battery {
            x -= tw + 12.0;
            p.text(&label, Rect::new(x, r.y, tw + 4.0, r.h), &style, tk.text);
            x -= 26.0;
            p.text(&s(glyph), Rect::new(x, r.y, 26.0, r.h), &sym(18.0), tk.text);
        }
    }

    // The sign-in card.
    if !curtain {
        draw_card(p, app, l.card);
    }

    // The preview says what it is, so nobody thinks the PC is locked.
    if app.backend == Backend::Preview {
        let r = Rect::new((w - 440.0) / 2.0, 16.0, 440.0, 30.0);
        island(p, r, 15.0, &tk, 1.0);
        p.text(
            tr("Preview: nothing is locked, and no password is checked. Esc closes it."),
            r.inset(12.0, 0.0),
            &t(app, 12.0, Weight::Normal).align(Align::Center),
            tk.text_secondary,
        );
    }
}

fn draw_card(p: &mut Painter, app: &mut App, card: Rect) {
    let tk = app.theme.tokens;
    let cx = card.x + card.w / 2.0;
    let y = card.y + 128.0;
    let row_y = y + 82.0;
    // One island holds it all, like a flyout on the desktop.
    let panel = Rect::new(card.x - 24.0, card.y - 28.0, card.w + 48.0, row_y + 30.0 + 24.0 - (card.y - 28.0));
    island(p, panel, 28.0, &tk, 1.0);

    // The account: a round badge with its first letter, ringed, and its name.
    p.fill_circle(cx, card.y + 36.0, 39.0, tk.accent.mix(Color::WHITE, 0.45).with_alpha(0.7));
    p.fill_circle(cx, card.y + 36.0, 36.0, tk.accent);
    let initial = app.user.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    if initial.is_empty() {
        p.text(&s(symbols::PERSON), Rect::new(cx - 36.0, card.y, 72.0, 72.0), &sym(34.0), tk.text_on_accent);
    } else {
        p.text(&initial, Rect::new(cx - 36.0, card.y, 72.0, 72.0), &t(app, 30.0, Weight::SemiBold).align(Align::Center), tk.text_on_accent);
    }
    let name = if app.user.is_empty() { tr("Sign in") } else { app.user.as_str() };
    let name = name.to_owned();
    p.text(&name, Rect::new(card.x, card.y + 82.0, card.w, 30.0), &t(app, 20.0, Weight::SemiBold).align(Align::Center), tk.text);

    match app.stage {
        Stage::Password { failure, busy } => {
            let field = Rect::new(card.x + 16.0, y, card.w - 32.0, 40.0);
            p.fill_round(field, 10.0, if app.hover == Hit::Field { tk.control_hover } else { tk.control });
            p.stroke_round(field.inset(0.75, 0.75), 9.25, tk.accent, 1.5);
            let submit = Rect::new(field.right() - 36.0, field.y + 4.0, 32.0, 32.0);
            let text_r = Rect::new(field.x, field.y, field.w - 40.0, field.h);
            let theme = app.theme.clone();
            let caret = app.caret_on && !busy;
            app.password.paint_text(p, text_r, &theme, true, caret);
            app.hits.push((text_r, Hit::Field, tr("Password")));
            p.fill_round(submit, 8.0, if app.hover == Hit::Submit { tk.accent_hover } else { tk.accent });
            // An arrow that points the way you read.
            p.upright(submit, |p| p.text(&s(symbols::ARROW_FORWARD), submit, &sym(20.0), tk.text_on_accent));
            app.hits.push((submit, Hit::Submit, tr("Sign in")));
            let line = Rect::new(card.x, field.bottom() + 8.0, card.w, 22.0);
            if busy {
                p.text(tr("Signing in\u{2026}"), line, &t(app, 13.0, Weight::Normal).align(Align::Center), tk.text_secondary);
            } else if let Some(f) = failure {
                p.text(f.message(), line, &t(app, 13.0, Weight::Medium).align(Align::Center), tk.critical);
            }
        }
        Stage::Windows(_) | Stage::Curtain => {}
    }
    if let Some(note) = app.note {
        p.text(note, Rect::new(card.x, y + 8.0, card.w, 24.0), &t(app, 14.0, Weight::Normal).align(Align::Center), tk.text_secondary);
    }

    // PIN and Windows' own sign-in options, always one tap away.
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
        p.fill_round(r, 15.0, if app.hover == hit { tk.group_hover } else { tk.group });
        p.text(label, r, &style, tk.text);
        app.hits.push((r, hit, label));
        x += lw + 8.0;
    }
}

#[cfg(test)]
mod tests {
    use super::split_time;

    #[test]
    fn the_clock_splits_off_am_and_pm_only() {
        assert_eq!(split_time("12:13 AM"), ("12:13", "AM"));
        assert_eq!(split_time("7:05 p.m."), ("7:05", "p.m."));
        assert_eq!(split_time("23:59"), ("23:59", ""));
        assert_eq!(split_time("\u{0661}\u{0662}:\u{0661}\u{0663} \u{0635}"), ("\u{0661}\u{0662}:\u{0661}\u{0663}", "\u{0635}"));
    }
}
