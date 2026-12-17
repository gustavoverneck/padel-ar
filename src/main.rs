//! Padel AR: a webcam vê você e sua raquete de pingue-pongue; o jogo vai no projetor.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod calib;
mod game;
mod render;
mod vision;

use audio::Audio;
use calib::{draw_skeleton, raised, Calibration, Preview};
use game::{Game, Level, MoveMode, Phase, PlayerInput, Swing};
use macroquad::prelude::*;
use render::ui::{rounded, u, Ui, BLUE, GREEN, INK, ORANGE, SOFT};
use render::Scene;
use std::time::Duration;
use vision::{Source, Vision};

struct Args {
    camera: u32,
    replay: Option<String>,
    vsync: bool,
    fps: f64,
    fullscreen: bool,
    start: Option<String>,
    stats: bool,
    quality: Option<usize>,
}

fn args() -> Args {
    let mut a = Args { camera: 0, replay: None, vsync: false, fps: 120.0, fullscreen: false, start: None, stats: false, quality: None };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--camera" => a.camera = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--replay" => a.replay = it.next(),
            "--vsync" => a.vsync = true,
            "--fps" => a.fps = it.next().and_then(|v| v.parse().ok()).unwrap_or(120.0f64).clamp(30.0, 500.0),
            "--tela-cheia" => a.fullscreen = true,
            "--stats" => a.stats = true,
            "--qualidade" => a.quality = it.next().and_then(|v| v.parse().ok()).map(|q: usize| q.min(3)),
            "--iniciar" => a.start = it.next(), // demo | mouse | camera
            _ => eprintln!("opção desconhecida: {k}"),
        }
    }
    a
}

fn conf() -> macroquad::conf::Conf {
    let a = args();
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            window_title: "Padel AR".into(),
            window_width: 1280,
            window_height: 720,
            high_dpi: true,
            fullscreen: a.fullscreen,
            sample_count: 4,
            platform: miniquad::conf::Platform { swap_interval: Some(a.vsync as i32), ..Default::default() },
            ..Default::default()
        },
        draw_call_vertex_capacity: 10_000,
        draw_call_index_capacity: 60_000,
        ..Default::default()
    }
}

#[derive(PartialEq)]
enum Screen {
    Menu,
    Calib,
    Play,
}

struct Settings {
    level: Level,
    mode: MoveMode,
    games: u8,
    right: bool,
    camera: u32,
    /// Atraso que não dá para medir por dentro: exposição da webcam + projetor.
    lag_ms: f32,
    /// Ajusta `lag_ms` sozinho pelos golpes; desliga quando o jogador mexe.
    auto_lag: bool,
    singles: bool,
}

/// Reduz a resolução interna se o PC não mantiver a fluidez, e devolve quando sobra.
struct Quality {
    level: usize,
    avg: f32,
    timer: f32,
    target: Option<RenderTarget>,
    fixed: bool,
}

impl Quality {
    const SCALE: [f32; 4] = [1.0, 0.75, 0.6, 0.45];

    /// `work`: segundos gastos no quadro, fora a espera do limitador.
    fn update(&mut self, work: f32, dt: f32) {
        self.avg += (work - self.avg) * 0.04;
        self.timer += dt;
        if self.fixed {
            return;
        }
        if self.timer > 2.0 && self.avg > 0.0185 && self.level < 3 {
            self.level += 1;
            self.timer = 0.0;
        } else if self.timer > 12.0 && self.avg < 0.005 && self.level > 0 {
            self.level -= 1;
            self.timer = 0.0;
        }
    }
    fn target(&mut self) -> Option<RenderTarget> {
        if self.level == 0 {
            self.target = None;
            return None;
        }
        let s = Self::SCALE[self.level];
        let (w, h) = ((screen_width() * s) as u32, (screen_height() * s) as u32);
        if self.target.as_ref().is_none_or(|t| t.texture.width() as u32 != w || t.texture.height() as u32 != h) {
            let t = render_target_ex(w.max(16), h.max(16), RenderTargetParams { sample_count: 1, depth: true });
            t.texture.set_filter(FilterMode::Linear);
            self.target = Some(t);
        }
        self.target.clone()
    }
}

/// Traduz a visão para a entrada do jogo. Feito no último instante antes de simular.
fn camera_input(v: &Vision, lag_ms: f32, last_id: &mut u32) -> (PlayerInput, bool) {
    let mut t = v.shared.track.lock().unwrap();
    let cal = *v.shared.calib.lock().unwrap();
    let now = vision::now();
    let mut i = PlayerInput::default();
    let mut up = false;
    if let Some(b) = t.body {
        let ahead = b.j[vision::L_SHOULDER].v.x + b.j[vision::R_SHOULDER].v.x;
        let x = b.shoulders().x + ahead * 0.5 * ((now - b.t) as f32).clamp(0.0, 0.1) * 0.7;
        i.body_x = (x - cal.center_x) / cal.scale * 0.5;
        let a = vision::arms_at(&t, cal.right_handed, now);
        (i.racket, i.main_arm, i.free_arm) = (a.racket, a.main, a.free);
        up = t.racket.is_some_and(|r| now - r.t < 0.4 && raised(&b, r.p));
    }
    let soft = vision::swing::SwingDetector::SOFT;
    let swing = |s: vision::SwingEvent| Swing {
        age: ((now - s.t) as f32 + lag_ms / 1000.0).min(0.35),
        dir: s.dir,
        power: ((s.speed - soft) / (19.0 - soft)).clamp(0.0, 1.0),
    };
    if let Some(s) = t.swings.drain(..).last() {
        *last_id = s.id;
        i.swing = Some(swing(s));
    }
    i.refine = t.swing_live.filter(|s| s.id == *last_id).map(swing);
    (i, up)
}

/// Mouse: posição = raquete, clique = golpe na direção do movimento.
fn mouse_input(prev: &mut Vec2) -> PlayerInput {
    let m = Vec2::from(mouse_position());
    let q = vec2(m.x / screen_width() * 2.0 - 1.0, 1.0 - m.y / screen_height() * 2.0);
    let d = q - *prev;
    *prev = prev.lerp(q, 0.25);
    let hit = is_mouse_button_pressed(MouseButton::Left) || is_key_pressed(KeyCode::Space);
    PlayerInput {
        body_x: q.x * 1.6,
        racket: Some(vec2(q.x * 1.6 + 0.3, q.y * 1.6)),
        swing: hit.then(|| Swing { age: 0.0, dir: (d * 6.0 + vec2(q.x * 0.4, 0.25)).normalize_or_zero(), power: (0.35 + d.length() * 2.5).min(1.0) }),
        ..Default::default()
    }
}

fn hud(ui: &Ui, g: &Game) {
    let (h, k) = (screen_height(), u());
    let names = if g.singles { ["Você", "Léo"] } else { ["Você e Bia", "Léo e Nina"] };
    ui.panel(24.0 * k, 22.0 * k, 330.0 * k, 104.0 * k);
    for t in 0..2 {
        let y = (60.0 + 44.0 * t as f32) * k;
        if game::team_of(g.score.server()) == t {
            draw_circle(48.0 * k, y - 9.0 * k, 7.0 * k, Color::new(0.80, 0.88, 0.10, 1.0));
        }
        ui.text(names[t], 66.0 * k, y, 25.0, 0.0, INK);
        ui.text(&g.score.games[t].to_string(), 262.0 * k, y, 27.0, 0.5, SOFT);
        ui.text(g.score.label(t), 316.0 * k, y, 30.0, 0.5, if t == 0 { BLUE } else { ORANGE });
    }
    draw_line(40.0 * k, 74.0 * k, 338.0 * k, 74.0 * k, 1.5 * k, Color::new(0.8, 0.87, 0.93, 1.0));
    if !g.message.is_empty() {
        let c = match g.phase { Phase::Over { team: 0, .. } => GREEN, Phase::Over { .. } => ORANGE, _ => BLUE };
        ui.banner(&g.message, h * 0.27, 54.0, c);
    }
    if let Some((q, t)) = g.last_quality.filter(|q| q.1 < 0.7) {
        let (s, c) = if q > 0.75 { ("Perfeito!", GREEN) } else if q > 0.45 { ("Bom", BLUE) } else { ("Fora do tempo", ORANGE) };
        ui.banner(s, h * 0.86 - t * 40.0 * k, 34.0, c);
    }
}

fn draw_stats(ui: &Ui, v: Option<&Vision>, q: &Quality, set: &Settings) {
    let k = u();
    let mut l = vec![format!("jogo {} fps · {:.1} ms · qualidade {}%", get_fps(), q.avg * 1000.0, (Quality::SCALE[q.level] * 100.0) as i32)];
    if let Some(v) = v {
        let s = v.shared.track.lock().unwrap().stats.clone();
        l.push(format!("câmera {} · {:.0} fps reais", s.cam_desc, s.cam_fps));
        l.push(format!("raquete {:.1} ms · pose {:.0} ms a {:.0} Hz", s.track_ms, s.pose_ms, s.pose_hz));
        l.push(format!("compensação [ ]: {:.0} ms{}", set.lag_ms, if set.auto_lag { " (automática)" } else { "" }));
    }
    let h = 26.0 * l.len() as f32 + 16.0;
    let y = screen_height() - (h + 16.0) * k;
    rounded(16.0 * k, y, 420.0 * k, h * k, 12.0 * k, Color::new(0.05, 0.1, 0.2, 0.72));
    for (i, s) in l.iter().enumerate() {
        ui.text(s, 30.0 * k, y + (28.0 + 26.0 * i as f32) * k, 17.0, 0.0, WHITE);
    }
}

#[macroquad::main(conf)]
async fn main() {
    let a = args();
    let ui = Ui::new();
    let mut audio = Audio::new().await;
    let mut scene = Scene::new();
    let mut set = Settings { level: Level::Easy, mode: MoveMode::Auto, games: 2, right: true, camera: a.camera, lag_ms: 70.0, auto_lag: true, singles: false };
    let mut quality = Quality { level: a.quality.unwrap_or(0), avg: 0.008, timer: 0.0, target: None, fixed: a.quality.is_some() };
    let seed = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let demo = |l, one| Game::new(l, MoveMode::Auto, 9, true, true, one, seed());

    let mut screen = Screen::Menu;
    let mut g = demo(Level::Normal, false);
    let mut vis: Option<Vision> = None;
    let mut cal = Calibration::new();
    let mut cam = Preview::default();
    let (mut sel, mut paused, mut show_cam, mut stats, mut full) = (0usize, false, true, a.stats, a.fullscreen);
    let mut mouse_prev = Vec2::ZERO;
    let mut swing_id = 0u32;
    let mut notice: Option<(String, f64)> = None;
    let mut raise_hold = 0.0f32;
    let mut auto = a.start.clone();
    let mut last = vision::now();
    let mut work = 0.004;
    let period = 1.0 / a.fps;

    loop {
        // Limitador ANTES de ler a entrada: a espera não vira atraso.
        // PC com folga roda a 240 fps: cada quadro sai mais fresco.
        let fast = a.fps == 120.0 && quality.level == 0 && quality.avg < 0.0022;
        let due = last + if fast { 1.0 / 240.0 } else { period };
        let wait = due - vision::now();
        if !a.vsync && wait > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
        let t0 = vision::now();
        let dt = (t0 - last) as f32;
        last = t0;

        if is_key_pressed(KeyCode::F11) || is_key_pressed(KeyCode::F) {
            full = !full;
            set_fullscreen(full);
        }
        if is_key_pressed(KeyCode::F3) {
            stats = !stats;
        }
        if is_key_pressed(KeyCode::M) {
            audio.muted = !audio.muted;
        }
        if let (true, Some(v)) = (is_key_pressed(KeyCode::F9), &vis) {
            let msg = match vision::record::Recorder::create() {
                Ok(r) => {
                    let m = format!("Gravando 20 s em {}", r.path.display());
                    *v.shared.record.lock().unwrap() = Some(r);
                    m
                }
                Err(e) => format!("Não consegui gravar: {e}"),
            };
            notice = Some((msg, vision::now() + 5.0));
        }
        let enter = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);
        let esc = is_key_pressed(KeyCode::Escape);
        audio.set_music(screen == Screen::Menu);
        if let Some(v) = &vis {
            cam.update(v);
        }

        match screen {
            Screen::Menu => {
                g.update(dt, &PlayerInput::default());
                g.sfx.clear();
                if matches!(g.phase, Phase::Finished { .. }) {
                    g = demo(Level::Normal, set.singles);
                }
                let tgt = quality.target();
                render_world(&mut scene, &g, None, dt, &quality, tgt);

                const N: usize = 9;
                let old = sel;
                if is_key_pressed(KeyCode::Down) || is_key_pressed(KeyCode::S) {
                    sel = (sel + 1) % N;
                }
                if is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::W) {
                    sel = (sel + N - 1) % N;
                }
                let k = u();
                let (pw, rh) = (470.0 * k, 50.0 * k);
                let ph = rh * N as f32 + 150.0 * k;
                let (x, y) = (50.0 * k, (screen_height() - ph) * 0.5);
                ui.panel(x, y, pw, ph);
                ui.text("Padel AR", x + pw * 0.5, y + 72.0 * k, 56.0, 0.5, BLUE);
                ui.text("jogue com sua raquete de pingue-pongue", x + pw * 0.5, y + 102.0 * k, 19.0, 0.5, SOFT);
                let m = Vec2::from(mouse_position());
                let moved = mouse_delta_position() != Vec2::ZERO;
                let mut act = enter || is_key_pressed(KeyCode::Right);
                let items = [
                    ("Jogar com a webcam", String::new()),
                    ("Jogar com o mouse", String::new()),
                    ("Partida", if set.singles { "1 contra 1" } else { "Duplas" }.into()),
                    ("Dificuldade", match set.level { Level::Easy => "Fácil", Level::Normal => "Normal", Level::Hard => "Difícil" }.into()),
                    ("Movimento", match set.mode { MoveMode::Auto => "Automático", MoveMode::Mixed => "Misto", MoveMode::Free => "Livre" }.into()),
                    ("Games para vencer", set.games.to_string()),
                    ("Mão da raquete", if set.right { "Direita" } else { "Esquerda" }.into()),
                    ("Câmera", set.camera.to_string()),
                    ("Sair", String::new()),
                ];
                for (i, (name, val)) in items.iter().enumerate() {
                    let ry = y + 122.0 * k + rh * i as f32;
                    let over = Rect::new(x, ry, pw, rh).contains(m);
                    if over && moved {
                        sel = i;
                    }
                    if over && is_mouse_button_pressed(MouseButton::Left) {
                        sel = i;
                        act = true;
                    }
                    let on = sel == i;
                    if on {
                        rounded(x + 20.0 * k, ry + 3.0 * k, pw - 40.0 * k, rh - 6.0 * k, 20.0 * k, BLUE);
                    }
                    let (c, c2) = if on { (WHITE, WHITE) } else { (INK, BLUE) };
                    ui.text(name, x + 44.0 * k, ry + 34.0 * k, 26.0, 0.0, c);
                    ui.text(val, x + pw - 44.0 * k, ry + 34.0 * k, 26.0, 1.0, c2);
                }
                if old != sel {
                    audio.one(&audio.click, 0.35);
                }
                let (mut go_cam, mut go_mouse) = (false, false);
                if act {
                    audio.one(&audio.ok, 0.5);
                    match sel {
                        0 => go_cam = true,
                        1 => go_mouse = true,
                        2 => {
                            set.singles = !set.singles;
                            g = demo(Level::Normal, set.singles);
                        }
                        3 => set.level = match set.level { Level::Easy => Level::Normal, Level::Normal => Level::Hard, Level::Hard => Level::Easy },
                        4 => set.mode = match set.mode { MoveMode::Auto => MoveMode::Mixed, MoveMode::Mixed => MoveMode::Free, MoveMode::Free => MoveMode::Auto },
                        5 => set.games = match set.games { 1 => 2, 2 => 3, 3 => 6, _ => 1 },
                        6 => set.right = !set.right,
                        7 => set.camera = (set.camera + 1) % 4,
                        _ => break,
                    }
                }
                match auto.take().as_deref() {
                    Some("camera") => go_cam = true,
                    Some("mouse") => go_mouse = true,
                    _ => {}
                }
                if go_cam {
                    drop(vis.take()); // solta a câmera antes de reabrir
                    let src = match &a.replay { Some(p) => Source::Replay(p.into()), None => Source::Camera(set.camera) };
                    let v = Vision::start(src);
                    v.shared.calib.lock().unwrap().right_handed = set.right;
                    vis = Some(v);
                    cam = Preview::default();
                    cal = Calibration::new();
                    screen = Screen::Calib;
                } else if go_mouse {
                    g = Game::new(set.level, set.mode, set.games, set.right, false, set.singles, seed());
                    paused = false;
                    screen = Screen::Play;
                }
                if esc && screen == Screen::Menu {
                    sel = N - 1;
                }
            }
            Screen::Calib => {
                let v = vis.as_ref().expect("calibração usa a câmera");
                let ready = cal.update(v, dt, enter);
                cal.draw(&ui, v, &cam);
                if ready {
                    let c = *v.shared.calib.lock().unwrap();
                    let f = |b: u8| b as f32 / 255.0;
                    scene.shirt = Color::new(f(c.shirt[0]), f(c.shirt[1]), f(c.shirt[2]), 1.0);
                    if let Some(m) = c.color {
                        let q = [m.d.x + 1.0 / 3.0, m.d.y + 1.0 / 3.0, 1.0 / 3.0 - m.d.x - m.d.y];
                        let mx = q.iter().fold(0.01f32, |a, b| a.max(*b));
                        scene.racket_color = Color::new(0.88 * (q[0] / mx).max(0.15), 0.88 * (q[1] / mx).max(0.15), 0.88 * (q[2] / mx).max(0.15), 1.0);
                    }
                    g = Game::new(set.level, set.mode, set.games, set.right, false, set.singles, seed());
                    v.shared.track.lock().unwrap().swings.clear();
                    audio.one(&audio.ok, 0.6);
                    paused = false;
                    raise_hold = 0.0;
                    screen = Screen::Play;
                }
                if esc {
                    vis = None;
                    g = demo(Level::Normal, set.singles);
                    screen = Screen::Menu;
                }
            }
            Screen::Play => {
                if is_key_pressed(KeyCode::C) {
                    show_cam = !show_cam;
                }
                if is_key_pressed(KeyCode::LeftBracket) {
                    set.auto_lag = false;
                    set.lag_ms = (set.lag_ms - 10.0).max(0.0);
                }
                if is_key_pressed(KeyCode::RightBracket) {
                    set.auto_lag = false;
                    set.lag_ms = (set.lag_ms + 10.0).min(250.0);
                }
                if esc {
                    paused = !paused;
                }
                let (input, up) = match &vis {
                    Some(v) => camera_input(v, set.lag_ms, &mut swing_id),
                    None => (mouse_input(&mut mouse_prev), false),
                };
                if !paused {
                    g.update(dt, &input);
                }
                // Golpes sempre atrasados = projetor ou câmera mais lentos que o previsto.
                if let (Some(early), true, true) = (g.timing.take(), set.auto_lag, vis.is_some()) {
                    set.lag_ms = (set.lag_ms - early.clamp(-0.15, 0.15) * 1000.0 * 0.15).clamp(20.0, 200.0);
                }
                for e in std::mem::take(&mut g.sfx) {
                    audio.play(e);
                }
                let tgt = quality.target();
                render_world(&mut scene, &g, Some(&input), dt, &quality, tgt);
                hud(&ui, &g);
                let k = u();
                if let (Some(v), true) = (&vis, show_cam) {
                    let h = 150.0 * k;
                    let w = h * cam.aspect;
                    let (x, y) = (screen_width() - w - 26.0 * k, 26.0 * k);
                    ui.panel(x - 6.0 * k, y - 6.0 * k, w + 12.0 * k, h + 12.0 * k);
                    cam.draw(x, y, w, h);
                    let t = v.shared.track.lock().unwrap();
                    if let Some(b) = &t.body {
                        draw_skeleton(b, x, y, h, k * 0.6);
                    }
                    if let Some(r) = &t.racket {
                        draw_circle_lines(x + r.p.x * h, y + r.p.y * h, 9.0 * k, 3.0 * k, if r.by_color { GREEN } else { ORANGE });
                    }
                    let lost = t.body.is_none();
                    let err = t.error.is_some();
                    drop(t);
                    if lost || err {
                        ui.banner(if err { "A câmera parou: Esc e volte ao menu" } else { "Volte para a frente da câmera" }, screen_height() * 0.5, 36.0, ORANGE);
                    }
                }
                let over = if let Phase::Finished { team } = g.phase { Some(team) } else { None };
                if paused || over.is_some() {
                    draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.1, 0.3, 0.5, 0.35));
                    let (w, h) = (620.0 * k, 250.0 * k);
                    let (x, y) = ((screen_width() - w) * 0.5, (screen_height() - h) * 0.5);
                    ui.panel(x, y, w, h);
                    let (title, c) = match over { Some(0) => ("Vitória!", GREEN), Some(_) => ("Fim de jogo", ORANGE), None => ("Pausa", BLUE) };
                    ui.text(title, x + w * 0.5, y + 84.0 * k, 60.0, 0.5, c);
                    ui.text(&format!("{} x {}", g.score.games[0], g.score.games[1]), x + w * 0.5, y + 136.0 * k, 40.0, 0.5, INK);
                    let s = match (over, &vis) {
                        (Some(_), Some(_)) => "Levante a raquete ou Enter: jogar de novo",
                        (Some(_), None) => "Enter: jogar de novo",
                        _ => "Enter: continuar",
                    };
                    ui.text(s, x + w * 0.5, y + 184.0 * k, 24.0, 0.5, INK);
                    ui.text("Backspace: menu", x + w * 0.5, y + 218.0 * k, 20.0, 0.5, SOFT);
                    raise_hold = if up && over.is_some() { raise_hold + dt } else { 0.0 };
                    if enter || raise_hold > 1.2 {
                        raise_hold = 0.0;
                        if over.is_some() {
                            g = Game::new(set.level, set.mode, set.games, set.right, false, set.singles, seed());
                        }
                        paused = false;
                    }
                    if is_key_pressed(KeyCode::Backspace) {
                        vis = None;
                        g = demo(Level::Normal, set.singles);
                        screen = Screen::Menu;
                    }
                }
            }
        }
        if stats {
            draw_stats(&ui, vis.as_ref(), &quality, &set);
        }
        if let Some((m, _)) = notice.as_ref().filter(|n| vision::now() < n.1) {
            ui.banner(m, 60.0 * u(), 18.0, INK);
        }
        if vis.as_ref().is_some_and(|v| v.shared.record.lock().unwrap().is_some()) {
            draw_circle(screen_width() * 0.5, 22.0 * u(), 9.0 * u(), RED);
        }
        // Tempo de CPU mais o tempo que a GPU fez o próximo quadro esperar.
        quality.update(work as f32, dt);
        let before = vision::now();
        next_frame().await;
        work = if a.vsync { before - t0 } else { vision::now() - t0 };
    }
}

fn render_world(s: &mut Scene, g: &Game, live: Option<&PlayerInput>, dt: f32, q: &Quality, tgt: Option<RenderTarget>) {
    let Some(t) = tgt else {
        clear_background(render::SKY);
        return s.draw(g, live, dt, true, None);
    };
    set_camera(&Camera2D { render_target: Some(t.clone()), ..Default::default() });
    clear_background(render::SKY);
    s.draw(g, live, dt, q.level < 2, Some(t.clone()));
    draw_texture_ex(&t.texture, 0.0, 0.0, WHITE, DrawTextureParams {
        dest_size: Some(vec2(screen_width(), screen_height())),
        flip_y: true,
        ..Default::default()
    });
}
