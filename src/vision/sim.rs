//! Jogador sintético para medir o reconhecimento: desenha raquete com borrão de
//! movimento, entrega a pose atrasada como a IA real e compara com o gabarito.

use super::racket::ColorModel;
use super::swing::SwingDetector;
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    /// Início do movimento para a frente e instante de velocidade máxima.
    pub t0: f64,
    pub peak: f64,
    pub dir: Vec2, // y para cima
}

pub struct Scenario {
    pub fps: f64,
    /// Tempo de exposição em fração do quadro: 1 = sala escura.
    pub shutter: f64,
    /// Duração do movimento para a frente.
    pub stroke: f64,
}

const S: f32 = 0.25; // tronco, em alturas de imagem
const SH: Vec2 = vec2(0.66, 0.42);

fn ease(k: f64) -> f32 {
    let k = k.clamp(0.0, 1.0);
    (k * k * k * (10.0 - 15.0 * k + 6.0 * k * k)) as f32
}

const READY: Vec2 = vec2(0.45, 0.25);
const CYCLE: f64 = 2.2;

/// Raquete em troncos a partir dos ombros (y para BAIXO) e o golpe do ciclo.
fn path(i: usize, stroke: f64) -> (Vec2, Vec2) {
    let _ = stroke;
    match i % 4 {
        0 => (vec2(1.45, 0.15), vec2(-0.85, -0.35)), // direita
        1 => (vec2(-1.15, 0.25), vec2(1.10, -0.25)), // esquerda
        2 => (vec2(0.95, 0.95), vec2(0.35, -1.15)),  // lob
        _ => (vec2(0.65, -1.15), vec2(-0.25, 0.75)), // smash
    }
}

pub fn racket_at(t: f64, stroke: f64) -> Vec2 {
    let i = (t / CYCLE) as usize;
    let k = t - i as f64 * CYCLE;
    let (a, b) = path(i, stroke);
    let wob = vec2((t * 5.0).sin() as f32, (t * 6.3).cos() as f32) * 0.03;
    wob + if k < 0.5 {
        READY
    } else if k < 1.0 {
        READY.lerp(a, ease((k - 0.5) / 0.5)) // preparação: rápida, mas não é golpe
    } else if k < 1.05 {
        a
    } else if k < 1.05 + stroke {
        a.lerp(b, ease((k - 1.05) / stroke))
    } else {
        b.lerp(READY, ease((k - 1.10 - stroke) / 0.5))
    }
}

pub fn strokes(n: usize, stroke: f64) -> Vec<Stroke> {
    (0..n)
        .map(|i| {
            let (a, b) = path(i, stroke);
            let t0 = i as f64 * CYCLE + 1.05;
            let d = (b - a).normalize();
            Stroke { t0, peak: t0 + stroke * 0.5, dir: vec2(d.x, -d.y) }
        })
        .collect()
}

fn render(t: f64, sc: &Scenario) -> Frame {
    let (w, h) = (320usize, 240usize);
    let mut acc = vec![0f32; w * h];
    const N: usize = 10;
    let r = S * 0.15 * h as f32;
    let open = sc.shutter / sc.fps;
    for k in 0..N {
        let c = (SH + racket_at(t - open * k as f64 / N as f64, sc.stroke) * S) * h as f32;
        for y in (c.y - r).max(0.0) as usize..((c.y + r) as usize + 1).min(h) {
            for x in (c.x - r).max(0.0) as usize..((c.x + r) as usize + 1).min(w) {
                if vec2(x as f32, y as f32).distance(c) < r {
                    acc[y * w + x] += 1.0 / N as f32;
                }
            }
        }
    }
    let mut seed = (t * 1e4) as u32 | 1;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let q = vec2(x as f32, y as f32) / h as f32 - SH;
            let bg: [f32; 3] = if x < 30 && y > 170 {
                [170.0, 44.0, 46.0] // almofada vermelha parada
            } else if (q - vec2(0.0, -0.17)).length() < 0.075 {
                [200.0, 148.0, 122.0]
            } else if q.x.abs() < 0.10 && (0.0..0.4).contains(&q.y) {
                [70.0, 84.0, 120.0]
            } else {
                [138.0, 128.0, 114.0]
            };
            let a = acc[y * w + x];
            for k in 0..3 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (seed >> 24) as f32 / 255.0 * 14.0 - 7.0;
                let v = bg[k] * (1.0 - a) + [178.0, 38.0, 42.0][k] * a + n;
                rgb[(y * w + x) * 3 + k] = v.clamp(0.0, 255.0) as u8;
            }
        }
    }
    Frame { w, h, rgb, t }
}

pub fn calib() -> Calib {
    let sc = Scenario { fps: 30.0, shutter: 0.1, stroke: 0.3 };
    let f = render(0.2, &sc);
    let c = SH + racket_at(0.2, 0.3) * S;
    Calib { color: Some(ColorModel::learn(&f, c, 0.022).unwrap()), center_x: SH.x, scale: S, ..Default::default() }
}

/// Pose verdadeira no instante t: pulso a 0,42 tronco da cabeça da raquete.
pub fn true_wrist(t: f64, stroke: f64) -> (Vec2, Vec2) {
    let r = racket_at(t, stroke);
    let s = vec2(0.36, 0.0);
    let w = r - (r - s).normalize_or_zero() * 0.42;
    let e = (s + w) * 0.5 + vec2(0.12, 0.15);
    (SH + w * S, SH + e * S)
}

fn body(t: f64, stroke: f64) -> Body {
    let mut j = [Joint::default(); 17];
    let mut n = (t * 9973.0) as u32 | 1;
    let mut jit = || {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        ((n >> 24) as f32 / 255.0 - 0.5) * 0.016
    };
    let mut set = |i: usize, p: Vec2| j[i] = Joint { p: p + vec2(jit(), jit()), conf: 0.8, ..Default::default() };
    let (w, e) = true_wrist(t, stroke);
    set(NOSE, SH + vec2(0.0, -0.6) * S);
    set(L_SHOULDER, SH + vec2(-0.36, 0.0) * S);
    set(R_SHOULDER, SH + vec2(0.36, 0.0) * S);
    set(L_HIP, SH + vec2(-0.25, 1.0) * S);
    set(R_HIP, SH + vec2(0.25, 1.0) * S);
    set(R_WRIST, w);
    set(R_ELBOW, e);
    Body { j, t }
}

#[derive(Debug, Default)]
pub struct Report {
    pub strokes: usize,
    pub hits: usize,
    pub false_pos: usize,
    /// Do instante de velocidade máxima até o aviso ao jogo, em ms (negativo = antes).
    pub delay_ms: f32,
    /// Erro angular médio da direção, em graus.
    pub angle: f32,
}

/// Roda a câmera simulada. A pose chega 45 ms depois e a ~25 Hz.
pub fn run(sc: &Scenario, n: usize) -> Report {
    let cal = calib();
    let mut tracker = racket::RacketTracker::default();
    let mut det = SwingDetector::default();
    let truth = strokes(n, sc.stroke);
    let mut used = vec![false; n];
    let mut rep = Report { strokes: n, ..Default::default() };
    let frames = (n as f64 * CYCLE * sc.fps) as usize;
    let mut pose: Option<Body> = None;
    let mut last_id = 0;
    for i in 0..frames {
        let t = i as f64 / sc.fps;
        if i % ((sc.fps / 25.0).ceil() as usize) == 0 && t > 0.05 {
            let mut b = body(t - 0.045, sc.stroke);
            if let Some(o) = pose {
                b.j[R_WRIST].v = o.j[R_WRIST].v.lerp((b.j[R_WRIST].p - o.j[R_WRIST].p) / (b.t - o.t) as f32, 0.6);
            }
            pose = Some(b);
        }
        let f = render(t, sc);
        let r = tracker.update(&f, pose.as_ref(), &cal, None);
        let Some(ev) = r.filter(|r| r.t == f.t).and_then(|r| det.update(&r, pose.map(|b| b.shoulders()), S, true)) else { continue };
        if last_id == ev.id {
            continue; // só atualização da força
        }
        last_id = ev.id;
        let hit = truth.iter().position(|s| ev.t > s.t0 && ev.t < s.t0 + sc.stroke + 0.08);
        match hit {
            Some(k) if !used[k] && ev.dir.dot(truth[k].dir) > 0.5 => {
                used[k] = true;
                rep.hits += 1;
                rep.delay_ms += (ev.t - truth[k].peak) as f32 * 1000.0;
                rep.angle += ev.dir.dot(truth[k].dir).clamp(-1.0, 1.0).acos().to_degrees();
            }
            _ => {
                println!("   falso em {:.2} do ciclo {} dir {:?} v {:.1}", ev.t % CYCLE, (ev.t / CYCLE) as usize % 4, ev.dir, ev.speed);
                rep.false_pos += 1
            }
        }
    }
    (0..n).filter(|k| !used[*k]).for_each(|k| println!("   perdeu ciclo {}", k % 4));
    rep.delay_ms /= rep.hits.max(1) as f32;
    rep.angle /= rep.hits.max(1) as f32;
    rep
}

pub const CASES: [(&str, Scenario); 6] = [
    ("60 fps, boa luz, golpe médio", Scenario { fps: 60.0, shutter: 0.5, stroke: 0.30 }),
    ("30 fps, boa luz, golpe médio", Scenario { fps: 30.0, shutter: 0.3, stroke: 0.30 }),
    ("30 fps, pouca luz, golpe médio", Scenario { fps: 30.0, shutter: 0.95, stroke: 0.30 }),
    ("30 fps, pouca luz, golpe rápido", Scenario { fps: 30.0, shutter: 0.95, stroke: 0.20 }),
    ("30 fps, golpe suave", Scenario { fps: 30.0, shutter: 0.6, stroke: 0.50 }),
    ("20 fps, escuro, golpe rápido", Scenario { fps: 20.0, shutter: 0.95, stroke: 0.22 }),
];

#[test]
fn reconhecimento_de_golpes() {
    for (name, sc) in &CASES {
        let r = run(sc, 40);
        println!("{name}: {}/{} golpes, {} falsos, aviso {:+.0} ms do pico, direção ±{:.0}°", r.hits, r.strokes, r.false_pos, r.delay_ms, r.angle);
        assert!(r.hits >= 38 && r.false_pos <= 2 && r.delay_ms < 20.0 && r.angle < 15.0, "{name}: {r:?}");
    }
}

/// O punho do boneco, quando aparece na tela, comparado com o punho verdadeiro.
#[test]
fn mao_acompanha_sem_atraso() {
    let sc = Scenario { fps: 30.0, shutter: 0.5, stroke: 0.30 };
    let cal = calib();
    let mut tracker = racket::RacketTracker::default();
    let mut filt = [filter::OneEuro::new(2.6, 20.0); 17];
    let mut t = Track::default();
    let (mut new, mut raw, mut n) = (0.0f32, 0.0f32, 0);
    for i in 2..(CYCLE * 8.0 * sc.fps) as usize {
        let now = i as f64 / sc.fps;
        let mut b = body(now - 0.045, sc.stroke);
        for k in 0..17 {
            b.j[k].p = filt[k].update(b.j[k].p, b.t);
            if let Some(o) = t.body {
                b.j[k].v = o.j[k].v.lerp((b.j[k].p - o.j[k].p) / (b.t - o.t) as f32, 0.6);
            }
        }
        t.body = Some(b);
        t.racket = tracker.update(&render(now, &sc), t.body.as_ref(), &cal, None);
        if let Some(r) = t.racket {
            t.trail.push_back((r.t, r.p));
            if t.trail.len() > 10 {
                t.trail.pop_front();
            }
        }
        for late in [0.005, 0.018, 0.030] {
            let show = now + late;
            let want = (true_wrist(show, sc.stroke).0 - SH) / S;
            let Some((_, w)) = arms_at(&t, true, show).main else { continue };
            new += vec2(w.x, -w.y).distance(want);
            raw += ((b.j[R_WRIST].p - SH) / S).distance(want);
            n += 1;
        }
    }
    let (new, raw) = (new / n as f32 * 50.0, raw / n as f32 * 50.0);
    println!("erro médio do punho: {new:.1} cm (pose pura: {raw:.1} cm)");
    assert!(new < raw * 0.7);
}

/// Raquete andando só para os lados, com borrão: o avanço medido deve ficar perto de zero.
#[test]
fn movimento_lateral_nao_vira_avanco() {
    for (fps, shutter) in [(30.0, 0.3), (30.0, 0.95), (60.0, 0.5)] {
        let sc = Scenario { fps, shutter, stroke: 0.3 };
        let cal = calib();
        let mut tracker = racket::RacketTracker::default();
        let mut est = super::paddle::PaddleEstimator::default();
        let (mut sum, mut worst, mut n) = (0.0f32, 0.0f32, 0);
        for i in 0..(CYCLE * 6.0 * fps) as usize {
            let t = i as f64 / fps;
            let pose = body(t - 0.045, 0.3);
            let Some(r) = tracker.update(&render(t, &sc), Some(&pose), &cal, None) else { continue };
            if !r.by_color {
                continue;
            }
            let f = est.update(&r, S).forward;
            if t > 1.0 {
                sum += f * f;
                worst = worst.max(f.abs());
                n += 1;
            }
        }
        let rms = (sum / n as f32).sqrt();
        println!("{fps} fps, exposição {shutter}: avanço falso médio {rms:.2} m/s, pior {worst:.2}");
        assert!(rms < 0.6, "{rms}");
    }
}
