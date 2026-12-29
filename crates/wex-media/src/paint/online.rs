//! Drawing the online pages: YouTube lists, the Spotify remote, the
//! downloads queue and the accounts page.

use wex_core::a11y::Role;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::media::fmt_time;
use wex_core::media::spotify::fmt_ms;
use wex_core::media::yt::{self, JobState};
use wex_core::{symbols, Rect};
use wex_win::gfx::{Align, Painter, Weight};

use super::{icon_button, pill, reg, s, slider, state, sym, sym_filled, toggle_button, Look};
use crate::app::*;
use crate::online::{On, Row, ROW_YT, SP_TOP, YT_TOP};

/// The page's content, scrolled: `y0` is where its top is now.
pub(super) fn draw(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32) {
    match app.lib_view {
        LibView::YouTube => draw_youtube(p, app, l, body, y0),
        LibView::Spotify => draw_spotify(p, app, l, body, y0),
        LibView::Downloads => draw_downloads(p, app, l, body, y0),
        LibView::Accounts => draw_accounts(p, app, l, body, y0),
        _ => {}
    }
}

/// A row of filter chips.
fn chips(p: &mut Painter, app: &mut App, l: &Look, x: f32, y: f32, labels: &[&str], sel: u8) {
    let style = l.t(13.0, Weight::Medium);
    let mut cx = x;
    for (i, label) in labels.iter().enumerate() {
        let on = sel == i as u8;
        let tw = p.gfx.measure(label, &style).0;
        let r = Rect::new(cx, y, tw + if on { 50.0 } else { 32.0 }, 32.0);
        let hit = Hit::On(On::Tab(i as u8));
        let hover = app.hover == hit;
        let st = wex_win::calm::State::new(hover, hover && app.press == Some(hit));
        wex_win::calm::chip(p, r, label, &style, on.then_some(symbols::CHECK), on, st, l.tk());
        reg(app, r, hit, label, Role::TabItem);
        if let Some(t) = app.targets.last_mut() {
            t.on = Some(on);
        }
        cx = r.right() + 8.0;
    }
}

/// A card with an icon, a title, some text and maybe a button.
#[allow(clippy::too_many_arguments)]
fn notice(p: &mut Painter, app: &mut App, l: &Look, r: Rect, icon: char, title: &str, text: &str, button: Option<(&str, On, char)>) {
    let m = l.m;
    wex_win::calm::card(p, r, wex_core::design::shape::CARD + 2.0, false, l.tk());
    p.stroke_round(r.inset(0.5, 0.5), wex_core::design::shape::CARD + 1.5, l.tk().stroke, 1.0);
    let ir = Rect::new(r.x + 20.0, r.y + 20.0, 48.0, 48.0);
    p.fill_round(ir, wex_core::design::shape::CONTROL + 2.0, wex_win::calm::accent_veil(l.tk()));
    p.text(&s(icon), ir, &sym(24.0), wex_win::calm::on_accent_veil(l.tk()));
    p.text(title, Rect::new(r.x + 84.0, r.y + 18.0, r.w - 104.0, 26.0), &l.t(15.0, Weight::SemiBold), m.on_surface);
    p.text(text, Rect::new(r.x + 84.0, r.y + 44.0, r.w - 104.0, r.h - 100.0), &l.t(13.0, Weight::Normal).wrapped(), m.on_surface_variant);
    reg(app, r, Hit::None, &format!("{title}. {text}"), Role::Text);
    if let Some((label, on, ic)) = button {
        pill(p, app, r.x + 84.0, r.bottom() - 56.0, Some(ic), label, Hit::On(on), 0, l);
    }
}

fn empty_text(p: &mut Painter, l: &Look, r: Rect, text: &str) {
    p.text(text, r, &l.t(14.0, Weight::Normal).wrapped(), l.m.on_surface_variant);
}

/// A picture from the web in a rounded box (a placeholder until it comes).
fn web_picture(p: &mut Painter, app: &mut App, l: &Look, r: Rect, url: &str, radius: f32, icon: char) {
    match app.thumb(url) {
        Some(b) => {
            if p.push_round_clip(r, radius, 1.0) {
                p.bitmap_cover(&b, r, 1.0);
                p.pop_layer();
            }
        }
        None => {
            p.fill_round(r, radius, l.tk().group_hover);
            p.text(&s(icon), r, &sym(r.h.min(r.w) * 0.42), l.m.on_surface_variant);
        }
    }
}

/// A list page's rows (shared by YouTube and Spotify).
fn rows(p: &mut Painter, app: &mut App, l: &Look, body: Rect, top: f32, row_h: f32) {
    let m = l.m;
    let Some(page) = app.online.page(app.lib_view).cloned() else { return };
    if page.loading {
        empty_text(p, l, Rect::new(body.x + 24.0, top + 8.0, body.w - 48.0, 40.0), tr("Loading…"));
    } else if let Some(e) = &page.error {
        empty_text(p, l, Rect::new(body.x + 24.0, top + 8.0, body.w - 48.0, 60.0), e);
    } else if page.rows.is_empty() && !page.key.starts_with("yt-search") {
        empty_text(p, l, Rect::new(body.x + 24.0, top + 8.0, body.w - 48.0, 40.0), tr("Nothing here."));
    }
    let first = ((body.y - top) / row_h).floor().max(0.0) as usize;
    let now_uri = app.online.sp_player.track.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
    let now_yt = app.online.current.as_ref().map(|(v, _)| v.id.clone()).unwrap_or_default();
    for (i, row) in page.rows.iter().enumerate().skip(first) {
        let r = Rect::new(body.x + 8.0, top + i as f32 * row_h, body.w - 8.0, row_h);
        if r.y > body.bottom() {
            break;
        }
        let hit = Hit::On(On::Item(i));
        let (title, sub, extra, playing, round, icon, video) = match row {
            Row::Video(e) => {
                let mut bits = vec![e.channel.clone()];
                if e.views > 0 {
                    bits.push(yt::fmt_views(e.views));
                }
                let dur = if e.duration > 0.0 { fmt_time(e.duration) } else { String::new() };
                (
                    e.title.clone(),
                    bits.into_iter().filter(|b| !b.is_empty()).collect::<Vec<_>>().join(" · "),
                    dur,
                    e.id == now_yt,
                    false,
                    symbols::SMART_DISPLAY,
                    true,
                )
            }
            Row::Channel(c) => (c.title.clone(), tr("Channel").into(), String::new(), false, true, symbols::PERSON, false),
            Row::YtList(pl) => {
                (pl.title.clone(), tr_fmt("{n} videos", &[("n", &pl.count)]), String::new(), false, false, symbols::PLAYLIST_PLAY, false)
            }
            Row::Track(t) => (t.name.clone(), t.artists.clone(), fmt_ms(t.ms), t.uri == now_uri, false, symbols::MUSIC_NOTE, false),
            Row::SpList(it, album) => {
                let sub = if *album {
                    tr_fmt("Album · {artist}", &[("artist", &it.sub)])
                } else {
                    tr_fmt("Playlist · {n} songs", &[("n", &it.count)])
                };
                (it.name.clone(), sub, String::new(), it.uri == app.online.sp_player.context, false, symbols::QUEUE_MUSIC, false)
            }
        };
        if playing {
            p.fill_round(r, wex_core::design::shape::CONTROL, wex_win::calm::accent_veil(l.tk()));
        }
        state(p, app, r, 12.0, hit, m.on_surface);
        let pic = if video {
            Rect::new(r.x + 8.0, r.y + 6.0, (row_h - 12.0) * 16.0 / 9.0, row_h - 12.0)
        } else {
            Rect::new(r.x + 12.0, r.y + 8.0, row_h - 16.0, row_h - 16.0)
        };
        let url = row.thumb().to_string();
        web_picture(p, app, l, pic, &url, if round { pic.h / 2.0 } else { 8.0 }, icon);
        if video && !extra.is_empty() {
            let style = l.t(11.0, Weight::Medium);
            let tw = p.gfx.measure(&extra, &style).0 + 10.0;
            let br = Rect::new(pic.right() - tw - 4.0, pic.bottom() - 20.0, tw, 16.0);
            p.fill_round(br, 4.0, wex_core::Color::rgba(0.0, 0.0, 0.0, 0.72));
            p.text(&extra, br, &style.align(Align::Center), wex_core::Color::WHITE);
        }
        let tx = pic.right() + 14.0;
        let buttons = if video { 92.0 } else { 80.0 };
        let tw = r.right() - tx - buttons;
        let tc = if playing { l.tk().text_accent } else { m.on_surface };
        let mid = r.y + r.h / 2.0;
        p.text(&title, Rect::new(tx, mid - 21.0, tw, 22.0), &l.t(14.0, Weight::Medium), tc);
        p.text(&sub, Rect::new(tx, mid + 1.0, tw, 20.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
        reg(app, r, hit, &format!("{title}, {sub}"), Role::ListItem);
        if let Some(t) = app.targets.last_mut() {
            t.on = Some(playing);
        }
        if video {
            let b = Rect::new(r.right() - 88.0, mid - 18.0, 36.0, 36.0);
            icon_button(
                p,
                app,
                b,
                symbols::MUSIC_NOTE,
                Hit::On(On::Download(i, true)),
                &tr_fmt("Download the sound of {title}", &[("title", &title)]),
                m.on_surface_variant,
                false,
            );
            let b = Rect::new(r.right() - 48.0, mid - 18.0, 36.0, 36.0);
            icon_button(
                p,
                app,
                b,
                symbols::DOWNLOAD,
                Hit::On(On::Download(i, false)),
                &tr_fmt("Download {title}", &[("title", &title)]),
                m.on_surface_variant,
                false,
            );
        } else if !extra.is_empty() {
            p.text(
                &extra,
                Rect::new(r.right() - 76.0, r.y, 60.0, r.h),
                &l.t(13.0, Weight::Normal).align(Align::Trailing),
                m.on_surface_variant,
            );
        } else {
            p.text(&s(symbols::KEYBOARD_ARROW_RIGHT), Rect::new(r.right() - 44.0, r.y, 32.0, r.h), &sym(20.0), m.on_surface_variant);
        }
    }
}

fn draw_youtube(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32) {
    let x = body.x + 24.0;
    let deep = app.online.yt.len() > 1;
    if !deep {
        chips(p, app, l, x, y0 + 8.0, &[tr("Search"), tr("Subscriptions"), tr("Playlists"), tr("Liked")], app.online.yt_tab);
    }
    let top = y0 + YT_TOP;
    if app.online.ytdlp.is_none() {
        let r = Rect::new(x, top, (body.w - 48.0).min(680.0), 168.0);
        notice(
            p,
            app,
            l,
            r,
            symbols::SMART_DISPLAY,
            tr("YouTube plays through yt-dlp"),
            "wexplorer Media plays YouTube natively (no browser) with yt-dlp, a free program you install once. \
             It is downloaded from its official releases and keeps itself up to date.",
            Some(if app.online.tool_busy {
                (tr("Installing…"), On::InstallTool, symbols::DOWNLOAD)
            } else {
                (tr("Install yt-dlp"), On::InstallTool, symbols::DOWNLOAD)
            }),
        );
        return;
    }
    let searching = app.online.yt.first().is_some_and(|p| p.key.starts_with("yt-search"));
    if searching && !deep && app.online.yt.first().is_some_and(|p| p.rows.is_empty() && !p.loading && p.error.is_none()) {
        empty_text(
            p,
            l,
            Rect::new(x, top + 8.0, body.w - 48.0, 60.0),
            tr("Search YouTube in the field above, or paste a link to play it. Downloads go to your Videos and Music folders."),
        );
    }
    rows(p, app, l, body, top, ROW_YT);
}

fn draw_spotify(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32) {
    let m = l.m;
    let x = body.x + 24.0;
    let w = (body.w - 48.0).min(900.0);
    if app.online.acc.spotify.is_none() {
        let has_id = !app.online.acc.spotify_client_id.is_empty();
        notice(
            p,
            app,
            l,
            Rect::new(x, y0 + 8.0, w.min(680.0), 168.0),
            symbols::SPEAKER,
            tr("Control Spotify from here"),
            "Sign in to browse your playlists, liked songs and albums, search, and play on the Spotify app or any Spotify Connect device. \
             Spotify needs a client ID from your own Spotify developer app (see Accounts).",
            Some(if has_id {
                (tr("Sign in to Spotify"), On::SignIn(1), symbols::LOGIN)
            } else {
                (tr("Open Accounts"), On::Accounts, symbols::ACCOUNT_CIRCLE)
            }),
        );
        return;
    }
    // The remote: what plays, where, and its controls.
    let pl = app.online.sp_player.clone();
    let card = Rect::new(x, y0 + 8.0, w, 152.0);
    wex_win::calm::card(p, card, 16.0, false, l.tk());
    p.stroke_round(card.inset(0.5, 0.5), 15.5, l.tk().stroke, 1.0);
    let art = Rect::new(card.x + 12.0, card.y + 12.0, 128.0, 128.0);
    let (title, artist, art_url, dur) = match &pl.track {
        Some(t) => (t.name.clone(), t.artists.clone(), t.art.clone(), t.ms),
        None => (tr("Nothing playing").to_string(), tr("Play something from your library below").to_string(), String::new(), 0),
    };
    web_picture(p, app, l, art, &art_url, 16.0, symbols::MUSIC_NOTE);
    let tx = art.right() + 20.0;
    let tw = card.right() - tx - 20.0;
    p.text(&title, Rect::new(tx, card.y + 14.0, tw, 26.0), &l.t(18.0, Weight::Medium), m.on_surface);
    p.text(&artist, Rect::new(tx, card.y + 40.0, tw, 22.0), &l.t(13.5, Weight::Normal), m.on_surface_variant);
    reg(app, Rect::new(tx, card.y + 14.0, tw, 48.0), Hit::None, &format!("Spotify: {title}, {artist}"), Role::Text);
    // Progress.
    let bar = Rect::new(tx, card.y + 74.0, tw, 12.0);
    let elapsed = if pl.playing { ((now() - app.online.sp_polled).max(0.0) * 1000.0) as u64 } else { 0 };
    let pos = (pl.progress_ms + elapsed).min(dur.max(1));
    let f = if dur > 0 { pos as f32 / dur as f32 } else { 0.0 };
    wex_win::calm::bar(p, Rect::new(bar.x, bar.y + 4.0, bar.w, 4.0), f, None, l.tk());
    if dur > 0 {
        let t = format!("{} / {}", fmt_ms(pos), fmt_ms(dur));
        p.text(&t, Rect::new(bar.x, bar.bottom() + 2.0, 160.0, 18.0), &l.t(11.5, Weight::Normal), m.on_surface_variant);
    }
    // Controls.
    let cy = card.bottom() - 52.0;
    let mut bx = tx - 8.0;
    toggle_button(p, app, Rect::new(bx, cy + 4.0, 40.0, 40.0), symbols::SHUFFLE, Hit::On(On::SpShuffle), tr("Shuffle"), pl.shuffle, l);
    bx += 44.0;
    // Previous on the left and next on the right, even in a right-to-left
    // language (the surface is mirrored there).
    let [prev_x, _, next_x] = wex_core::i18n::transport_order([bx, 0.0, bx + 96.0], p.mirrored());
    icon_button(
        p,
        app,
        Rect::new(prev_x, cy + 4.0, 40.0, 40.0),
        symbols::SKIP_PREVIOUS,
        Hit::On(On::SpPrev),
        tr("Previous"),
        m.on_surface,
        true,
    );
    bx += 44.0;
    let play = Rect::new(bx, cy, 48.0, 48.0);
    p.fill_round(play, 24.0, l.tk().accent);
    icon_button(
        p,
        app,
        play,
        if pl.playing { symbols::PAUSE } else { symbols::PLAY_ARROW },
        Hit::On(On::SpPlay),
        if pl.playing { tr("Pause") } else { tr("Play") },
        l.tk().text_on_accent,
        true,
    );
    bx += 52.0;
    icon_button(p, app, Rect::new(next_x, cy + 4.0, 40.0, 40.0), symbols::SKIP_NEXT, Hit::On(On::SpNext), tr("Next"), m.on_surface, true);
    bx += 44.0;
    let rep_icon = if pl.repeat == "track" { symbols::REPEAT_ONE } else { symbols::REPEAT };
    toggle_button(p, app, Rect::new(bx, cy + 4.0, 40.0, 40.0), rep_icon, Hit::On(On::SpRepeat), "Repeat", pl.repeat != "off", l);
    bx += 56.0;
    // Device and its volume.
    let dev = pl.device.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| tr("No device").into());
    let dr = pill(p, app, bx, cy + 4.0, Some(symbols::CAST), &dev, Hit::On(On::SpDevices), 2, l);
    if let Some(v) = pl.device.as_ref().and_then(|d| d.volume) {
        let vx = dr.right() + 16.0;
        let vw = (card.right() - 20.0 - vx).min(160.0);
        if vw > 60.0 {
            slider(
                p,
                app,
                Rect::new(vx, cy + 8.0, vw, 32.0),
                v as f32 / 100.0,
                Hit::On(On::SpVolume),
                tr("Spotify volume"),
                l.tk().control_stroke,
                l.tk().accent,
                false,
            );
        }
    }
    // The library.
    let deep = app.online.sp.len() > 1;
    if !deep {
        chips(p, app, l, x, y0 + 176.0, &[tr("Playlists"), tr("Liked songs"), tr("Albums")], app.online.sp_tab);
    }
    rows(p, app, l, body, y0 + SP_TOP, ROW_H);
}

fn draw_downloads(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32) {
    let m = l.m;
    let x = body.x + 24.0;
    let where_ = tr_fmt(
        "Videos are saved in {videos}, sound in {music} (and join your music library). Paste a link in the field above and press Enter to download it.",
        &[("videos", &crate::online::videos_dir().display()), ("music", &app.lib_dir.display())],
    );
    p.text(&where_, Rect::new(x, y0 + 4.0, body.w - 48.0, 44.0), &l.t(13.0, Weight::Normal).wrapped(), m.on_surface_variant);
    if app.online.jobs.is_empty() {
        empty_text(
            p,
            l,
            Rect::new(x, y0 + 64.0, body.w - 48.0, 40.0),
            tr("Nothing downloaded yet. The download buttons on YouTube's lists put videos here."),
        );
        return;
    }
    let jobs = app.online.jobs.clone();
    for (i, j) in jobs.iter().enumerate() {
        let r = Rect::new(body.x + 8.0, y0 + 56.0 + i as f32 * 80.0, body.w - 8.0, 72.0);
        if r.bottom() < body.y || r.y > body.bottom() {
            continue;
        }
        wex_win::calm::card(p, r, 16.0, false, l.tk());
        p.stroke_round(r.inset(0.5, 0.5), 15.5, l.tk().stroke, 1.0);
        let icon = if j.keep == yt::Keep::Audio { symbols::MUSIC_NOTE } else { symbols::SMART_DISPLAY };
        let ir = Rect::new(r.x + 16.0, r.y + 16.0, 40.0, 40.0);
        let tone = match j.state {
            JobState::Done(_) => l.tk().success,
            JobState::Failed(_) => l.tk().critical,
            _ => l.tk().accent,
        };
        p.fill_round(ir, wex_core::design::shape::CONTROL, tone.with_alpha(if l.dark { 0.20 } else { 0.13 }));
        p.text(&s(icon), ir, &sym(20.0), tone);
        let tx = ir.right() + 16.0;
        let tw = r.right() - tx - 140.0;
        p.text(&j.title, Rect::new(tx, r.y + 12.0, tw, 22.0), &l.t(14.0, Weight::Medium), m.on_surface);
        let st = j.status();
        let sc = if matches!(j.state, JobState::Failed(_)) { l.tk().critical } else { m.on_surface_variant };
        p.text(&st, Rect::new(tx, r.y + 34.0, tw, 18.0), &l.t(12.0, Weight::Normal), sc);
        if j.active() || j.state == JobState::Paused {
            let br = Rect::new(tx, r.y + 56.0, tw, 4.0);
            wex_win::calm::bar(p, br, j.fraction(), None, l.tk());
        }
        reg(app, r, Hit::None, &format!("{}, {st}", j.title), Role::ListItem);
        let mut bx = r.right() - 52.0;
        let cy = r.y + 16.0;
        let (rm_icon, rm_label) = if j.active() || j.state == JobState::Paused {
            (symbols::CLOSE, tr("Cancel"))
        } else {
            (symbols::DELETE, tr("Remove from the list"))
        };
        icon_button(
            p,
            app,
            Rect::new(bx, cy, 40.0, 40.0),
            rm_icon,
            Hit::On(On::Job(i, 1)),
            &format!("{rm_label}: {}", j.title),
            m.on_surface_variant,
            false,
        );
        bx -= 44.0;
        match &j.state {
            JobState::Running | JobState::Queued => {
                icon_button(
                    p,
                    app,
                    Rect::new(bx, cy, 40.0, 40.0),
                    symbols::PAUSE,
                    Hit::On(On::Job(i, 0)),
                    &tr_fmt("Pause {title}", &[("title", &j.title)]),
                    m.on_surface_variant,
                    false,
                );
            }
            JobState::Paused | JobState::Failed(_) => {
                icon_button(
                    p,
                    app,
                    Rect::new(bx, cy, 40.0, 40.0),
                    symbols::PLAY_ARROW,
                    Hit::On(On::Job(i, 0)),
                    &tr_fmt("Resume {title}", &[("title", &j.title)]),
                    m.on_surface_variant,
                    false,
                );
            }
            JobState::Done(path) if !path.is_empty() => {
                icon_button(
                    p,
                    app,
                    Rect::new(bx, cy, 40.0, 40.0),
                    symbols::FOLDER_OPEN,
                    Hit::On(On::Job(i, 2)),
                    &format!("Show {} in its folder", j.title),
                    m.on_surface_variant,
                    false,
                );
            }
            _ => {}
        }
    }
}

/// A text field on the accounts page (`secret` shows dots when not editing).
fn field(p: &mut Painter, app: &mut App, l: &Look, r: Rect, i: u8, label: &str, secret: bool) {
    let m = l.m;
    let focus = app.online.field_focus == Some(i);
    wex_win::calm::field(p, r, wex_core::design::shape::CONTROL, focus, app.hover == Hit::On(On::Field(i)), l.tk());
    let fr = Rect::new(r.x + 4.0, r.y, r.w - 8.0, r.h);
    let text = app.online.fields[i as usize].edit.text().to_string();
    if secret && !focus && !text.is_empty() {
        p.text(
            &"•".repeat(text.chars().count().min(24)),
            Rect::new(fr.x + 8.0, fr.y, fr.w - 16.0, fr.h),
            &l.t(14.0, Weight::Normal),
            m.on_surface,
        );
    } else {
        let th = app.theme.clone();
        let caret = app.caret_on;
        app.online.fields[i as usize].paint_text(p, fr, &th, focus, caret);
    }
    reg(app, r, Hit::On(On::Field(i)), label, Role::Edit);
}

fn section(p: &mut Painter, l: &Look, x: f32, y: f32, title: &str) {
    p.text(title, Rect::new(x, y, 600.0, 28.0), &l.t(14.0, Weight::SemiBold), l.m.on_surface);
}

fn draw_accounts(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32) {
    let m = l.m;
    let x = body.x + 24.0;
    let w = (body.w - 48.0).min(720.0);
    let small = l.t(13.0, Weight::Normal).wrapped();
    let mut y = y0 + 4.0;

    // The YouTube engine.
    section(p, l, x, y, tr("YouTube engine"));
    y += 34.0;
    let card = Rect::new(x, y, w, 132.0);
    wex_win::calm::card(p, card, wex_core::design::shape::CARD + 2.0, false, l.tk());
    p.stroke_round(card.inset(0.5, 0.5), wex_core::design::shape::CARD + 1.5, l.tk().stroke, 1.0);
    let status = match (&app.online.ytdlp, app.online.ytdlp_version.is_empty()) {
        (Some(p), false) => format!("yt-dlp {} · {}", app.online.ytdlp_version, p.display()),
        (Some(p), true) => format!("yt-dlp · {}", p.display()),
        (None, _) => tr("yt-dlp isn't installed.").into(),
    };
    p.text(&status, Rect::new(card.x + 20.0, card.y + 14.0, card.w - 40.0, 22.0), &l.t(14.0, Weight::Medium), m.on_surface);
    let ff = match crate::ytdlp::ffmpeg_dir() {
        Some(d) => tr_fmt("FFmpeg for downloads: {folder}", &[("folder", &d.display())]),
        None => tr("FFmpeg for downloads isn't there: videos download as single files, without covers.").into(),
    };
    let mut line2 = ff;
    if let Some((d, t)) = app.online.tool_progress {
        line2 = if t > 0 {
            tr_fmt("Downloading yt-dlp: {done}", &[("done", &format!("{:.0}%", d as f64 * 100.0 / t as f64))])
        } else {
            tr_fmt("Downloading yt-dlp: {done}", &[("done", &yt::fmt_bytes(d as f64))])
        };
    } else if !app.online.tool_msg.is_empty() {
        line2 = app.online.tool_msg.clone();
    }
    p.text(&line2, Rect::new(card.x + 20.0, card.y + 38.0, card.w - 40.0, 36.0), &small, m.on_surface_variant);
    reg(app, Rect::new(card.x + 20.0, card.y + 14.0, card.w - 40.0, 60.0), Hit::None, &format!("{status}. {line2}"), Role::Text);
    let busy = app.online.tool_busy;
    if app.online.ytdlp.is_some() {
        pill(
            p,
            app,
            card.x + 20.0,
            card.bottom() - 52.0,
            Some(symbols::UPDATE),
            if busy { tr("Updating…") } else { tr("Update yt-dlp") },
            Hit::On(On::UpdateTool),
            1,
            l,
        );
    } else {
        pill(
            p,
            app,
            card.x + 20.0,
            card.bottom() - 52.0,
            Some(symbols::DOWNLOAD),
            if busy { tr("Installing…") } else { tr("Install yt-dlp") },
            Hit::On(On::InstallTool),
            0,
            l,
        );
    }
    y = card.bottom() + 24.0;

    // Google.
    section(p, l, x, y, tr("YouTube account (Google)"));
    y += 34.0;
    let card = Rect::new(x, y, w, 250.0);
    wex_win::calm::card(p, card, wex_core::design::shape::CARD + 2.0, false, l.tk());
    p.stroke_round(card.inset(0.5, 0.5), wex_core::design::shape::CARD + 1.5, l.tk().stroke, 1.0);
    let help = "For subscriptions, playlists and liked videos: create an OAuth client of type “Desktop app” in Google Cloud Console \
                with the YouTube Data API v3 turned on, and enter its ID and secret. Searching and playing need no account.";
    p.text(help, Rect::new(card.x + 20.0, card.y + 12.0, card.w - 40.0, 56.0), &small, m.on_surface_variant);
    field(p, app, l, Rect::new(card.x + 20.0, card.y + 74.0, card.w - 40.0, 44.0), 0, tr("Google client ID"), false);
    field(p, app, l, Rect::new(card.x + 20.0, card.y + 126.0, card.w - 40.0, 44.0), 1, tr("Google client secret"), true);
    account_line(p, app, l, card, 0);
    y = card.bottom() + 24.0;

    // Spotify.
    section(p, l, x, y, "Spotify");
    y += 34.0;
    let card = Rect::new(x, y, w, 210.0);
    wex_win::calm::card(p, card, wex_core::design::shape::CARD + 2.0, false, l.tk());
    p.stroke_round(card.inset(0.5, 0.5), wex_core::design::shape::CARD + 1.5, l.tk().stroke, 1.0);
    let help = tr_fmt(
        "Create an app at developer.spotify.com, add {uri} as its Redirect URI, and enter its client ID. Playback needs Spotify Premium.",
        &[("uri", &wex_core::media::oauth::redirect_uri(wex_core::media::oauth::SPOTIFY.port))],
    );
    p.text(&help, Rect::new(card.x + 20.0, card.y + 12.0, card.w - 40.0, 56.0), &small, m.on_surface_variant);
    field(p, app, l, Rect::new(card.x + 20.0, card.y + 74.0, card.w - 40.0, 44.0), 2, tr("Spotify client ID"), false);
    account_line(p, app, l, card, 1);
    let _ = y;
}

/// Who is signed in, and the button to sign in or out.
fn account_line(p: &mut Painter, app: &mut App, l: &Look, card: Rect, svc: u8) {
    let m = l.m;
    let acc = if svc == 0 { app.online.acc.google.clone() } else { app.online.acc.spotify.clone() };
    let y = card.bottom() - 56.0;
    match acc {
        Some(a) => {
            let name = if a.name.is_empty() { tr("Signed in").to_string() } else { tr_fmt("Signed in as {name}", &[("name", &a.name)]) };
            let ir = Rect::new(card.x + 20.0, y + 4.0, 32.0, 32.0);
            p.fill_round(ir, 16.0, wex_win::calm::accent_veil(l.tk()));
            p.text(&s(symbols::PERSON), ir, &sym_filled(18.0), wex_win::calm::on_accent_veil(l.tk()));
            p.text(&name, Rect::new(ir.right() + 12.0, y, card.w - 220.0, 40.0), &l.t(14.0, Weight::Medium), m.on_surface);
            reg(app, Rect::new(ir.x, y, card.w - 200.0, 40.0), Hit::None, &name, Role::Text);
            pill(p, app, card.right() - 140.0, y, Some(symbols::LOGOUT), tr("Sign out"), Hit::On(On::SignOut(svc)), 2, l);
        }
        None => {
            let busy = app.online.signing[svc as usize];
            let label = if busy { tr("Waiting for the browser…") } else { tr("Sign in") };
            pill(p, app, card.x + 20.0, y, Some(symbols::LOGIN), label, Hit::On(On::SignIn(svc)), 0, l);
        }
    }
}
