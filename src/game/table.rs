//! Pingue-pongue. A raquete na tela é a sua: a bola só volta se encostar nela.
//!
//! A câmera entrega a raquete uns 50-100 ms atrasada. Em vez de pedir que o jogador
//! adivinhe, cada posição da raquete é comparada com a bola NO MESMO INSTANTE (o que
//! estava na tela quando ele se moveu). Se houve contato, a bola volta no tempo até
//! aquele instante e sai de novo. Por isso o erro só é confirmado depois de `GRACE`.

use super::{Level, Sfx};
use macroquad::math::{vec2, vec3, Vec2, Vec3};
use std::collections::VecDeque;

pub const HALF_W: f32 = 0.7625;
pub const HALF_L: f32 = 1.37;
pub const TOP: f32 = 0.76;
pub const NET: f32 = 0.1525;
pub const R: f32 = 0.02;
/// Plano onde a sua raquete fica, logo atrás do fim da mesa. O do adversário é o oposto.
pub const PLANE: f32 = 1.62;
const G: f32 = 9.81 * 0.5; // bola mais lenta com a trajetória de uma rápida
/// Arrasto do ar de uma bolinha de 2,7 g (por metro).
const DRAG: f32 = 0.12;
pub const DT: f32 = 1.0 / 240.0;
/// Quanto esperar por um golpe atrasado antes de dar o ponto ao adversário.
const GRACE: f64 = 0.30;
const KEEP: f32 = 1.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ball {
    pub p: Vec3,
    pub v: Vec3,
    /// Efeito em rad/s: + topspin (a bola cai mais), - backspin (flutua).
    pub w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    /// Quique na mesa: 0 = seu lado, 1 = lado do adversário.
    Table(usize),
    Net,
    Floor,
    Gone,
}

pub fn side(z: f32) -> usize {
    if z > 0.0 { 0 } else { 1 }
}

impl Ball {
    pub fn step(&mut self) -> Option<Ev> {
        let o = self.p;
        let sp = self.v.length();
        // Magnus: ~0,09·v² m/s² com efeito forte (~50 voltas/s).
        let magnus = -0.09 * sp * sp * (self.w / 300.0).clamp(-1.0, 1.0);
        self.v += (Vec3::NEG_Y * G - self.v * sp * DRAG + Vec3::Y * magnus) * DT;
        self.w *= 1.0 - 0.4 * DT;
        self.p += self.v * DT;
        let over = self.p.x.abs() <= HALF_W + R * 0.5 && self.p.z.abs() <= HALF_L + R * 0.5;
        if over && self.v.y < 0.0 && o.y >= TOP + R - 1e-4 && self.p.y < TOP + R {
            self.p.y = TOP + R;
            self.v.y = -self.v.y * 0.88;
            self.v.x *= 0.97;
            self.v.z *= 0.97;
            // Topspin acelera para a frente no quique; backspin freia.
            let k = (self.w / 300.0).clamp(-1.0, 1.0) * 0.12;
            self.v.z *= 1.0 + k;
            self.w *= 0.6;
            return Some(Ev::Table(side(self.p.z)));
        }
        let crossed = (o.z > 0.0) != (self.p.z > 0.0);
        if crossed && self.p.y < TOP + NET + R && self.p.y > TOP - 0.02 && self.p.x.abs() < HALF_W + 0.15 {
            self.p.z = if o.z > 0.0 { R * 1.2 } else { -R * 1.2 };
            self.v.z *= -0.08;
            self.v.x *= 0.3;
            self.v.y = self.v.y.min(0.0) * 0.3;
            return Some(Ev::Net);
        }
        if self.p.y < R && self.v.y < 0.0 {
            self.p.y = R;
            self.v.y *= -0.55;
            self.v.x *= 0.8;
            self.v.z *= 0.8;
            return Some(Ev::Floor);
        }
        if self.p.z.abs() > 5.0 || self.p.x.abs() > 4.0 {
            return Some(Ev::Gone);
        }
        None
    }
}

/// Simula até o primeiro quique na mesa: (ponto, tempo, altura ao passar a rede).
fn first_bounce(from: Vec3, v: Vec3) -> Option<(Vec3, f32, f32)> {
    let mut b = Ball { p: from, v, w: 0.0 };
    let (mut t, mut net) = (0.0, f32::MAX);
    for _ in 0..1500 {
        let o = b.p;
        let e = b.step();
        t += DT;
        if (o.z > 0.0) != (b.p.z > 0.0) {
            net = b.p.y;
        }
        match e {
            Some(Ev::Table(_)) => return Some((b.p, t, net)),
            Some(_) => return None,
            None => {}
        }
    }
    None
}

/// Velocidade para sair de `from` e quicar em `to` (x, z) do outro lado, passando a rede.
/// Corrige o arrasto do ar por tentativa: mira, simula e ajusta o alvo.
pub fn aim(from: Vec3, to: Vec2, mut time: f32) -> Vec3 {
    let mut best = Vec3::ZERO;
    for _ in 0..14 {
        let mut target = vec3(to.x, TOP + R, to.y);
        for _ in 0..8 {
            let d = target - from;
            best = vec3(d.x / time, (d.y + 0.5 * G * time * time) / time, d.z / time);
            let Some((p, _, _)) = first_bounce(from, best) else { break };
            let err = vec3(to.x - p.x, 0.0, to.y - p.z);
            if err.length() < 0.008 {
                break;
            }
            target += err;
        }
        if first_bounce(from, best).is_some_and(|(p, _, net)| net > TOP + NET + R + 0.02 && side(p.z) != side(from.z)) {
            return best;
        }
        time += 0.05; // arco mais alto
    }
    best
}

#[derive(Clone, Copy, Debug)]
pub struct Live {
    pub ball: Ball,
    /// 0 = você bateu por último, 1 = adversário.
    pub hitter: usize,
    /// Quiques do lado de quem recebe.
    pub bounces: u8,
    pub net: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Won {
    Point,
    Game,
    Match,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Serve { wait: f32 },
    Rally,
    Over { wait: f32, won: Won, team: usize },
    Finished { team: usize },
}

/// Raquete no plano: x e altura, em metros, no instante `t` (relógio do programa),
/// com a inclinação da face e o avanço em direção à mesa.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub t: f64,
    pub p: Vec2,
    /// Inclinação da face, em radianos.
    pub tilt: f32,
    /// Eixo da inclinação (unitário, y para cima). O sentido é decidido no golpe.
    pub axis: Vec2,
    /// Velocidade em direção à mesa, m/s.
    pub forward: f32,
    /// O sentido do eixo é conhecido (mouse); na câmera, não.
    pub signed: bool,
    /// Quanto a raquete está à frente do corpo, em metros (REACH0 = braço meio estendido).
    pub reach: f32,
}

impl Sample {
    #[allow(dead_code)]
    pub fn flat(t: f64, p: Vec2) -> Sample {
        Sample { t, p, tilt: 0.0, axis: Vec2::Y, forward: 0.0, signed: true, reach: REACH0 }
    }
}

/// Avanço "normal" (braço meio estendido): a raquete fica no plano de rebatida.
pub const REACH0: f32 = 0.30;

/// Profundidade (z) da sua raquete para um avanço: braço esticado pega a bola antes,
/// recolhido pega depois.
pub fn paddle_plane(reach: f32) -> f32 {
    (PLANE + REACH0 - reach).clamp(PLANE - 0.40, PLANE + 0.30)
}

/// Normal da face (aponta para a mesa, -z). A câmera não diz se a face está aberta ou
/// fechada; o contexto decide: escovar para cima = topspin (fechada), cortar para baixo
/// = backspin (aberta), smash = fechada, para o lado = virada para o lado; senão aberta.
pub fn face_normal(tilt: f32, axis: Vec2, vel: Vec2, ball_y: f32, x: f32, signed: bool) -> Vec3 {
    if tilt <= 0.0 {
        return Vec3::NEG_Z;
    }
    if signed {
        let (sn, c) = tilt.sin_cos();
        return vec3(axis.x * sn, axis.y * sn, -c).normalize_or(Vec3::NEG_Z);
    }
    let a = if axis.y < 0.0 || (axis.y == 0.0 && axis.x < 0.0) { -axis } else { axis };
    let s = if a.y > 0.5 {
        if vel.y > 1.2 || (vel.y < -1.2 && ball_y > TOP + 0.45) { -1.0 } else { 1.0 }
    } else if vel.x.abs() > 0.6 {
        vel.x.signum() * a.x.signum()
    } else {
        -x.signum() * a.x.signum() // para o meio da mesa
    };
    let (sn, c) = tilt.sin_cos();
    vec3(a.x * s * sn, a.y * s * sn, -c).normalize_or(Vec3::NEG_Z)
}

/// Contato bola-raquete: reflexão na face (restituição 0,88), atrito da borracha
/// (metade da velocidade tangencial fica) e o efeito que esse atrito gera.
pub const MU: f32 = 0.3;
pub const SPIN: f32 = 120.0;
pub fn contact(ball_v: Vec3, vp: Vec3, n: Vec3) -> (Vec3, f32) {
    let rel = ball_v - vp;
    let vn = rel.dot(n);
    let tangent = rel - n * vn;
    let v = if vn < 0.0 { vp + n * (-0.88 * vn) + tangent * MU } else { vp + n * 0.6 };
    let up = (Vec3::Y - n * n.y).normalize_or(Vec3::Y);
    (v.clamp_length_max(22.0), ((vp - ball_v).dot(up) * SPIN).clamp(-420.0, 420.0))
}

/// Onde o lance cai: (x, z, tempo, vale, rede). Vale = quica do lado do adversário.
pub fn landing(from: Vec3, v: Vec3, w: f32) -> (Vec2, f32, bool, bool) {
    let mut b = Ball { p: from, v, w };
    let mut t = 0.0;
    let mut cross_top: Option<(Vec2, f32)> = None;
    for _ in 0..1500 {
        let o = b.p;
        let e = b.step();
        t += DT;
        if o.y >= TOP && b.p.y < TOP && cross_top.is_none() {
            cross_top = Some((vec2(b.p.x, b.p.z), t));
        }
        match e {
            Some(Ev::Table(k)) => return (vec2(b.p.x, b.p.z), t, k == side(-from.z), false),
            Some(Ev::Net) => return (vec2(b.p.x, -0.05 * from.z.signum()), t, false, true),
            Some(_) => break,
            None => {}
        }
    }
    let (p, t) = cross_top.unwrap_or((vec2(b.p.x, b.p.z), t));
    (p, t, false, false)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Opponent {
    pub x: f32,
    pub vx: f32,
    pub swing_t: f32,
    pub prep_t: f32,
    pub side: f32,
    pub cheer: f32,
}

/// Resultado do último contato, para a tela.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    /// 0 = no centro da raquete, 1 = na borda.
    pub off: f32,
    pub age: f32,
    /// Velocidade da raquete no contato, m/s.
    pub speed: f32,
    /// Efeito dado: + topspin, - backspin.
    pub spin: f32,
}

pub struct TableGame {
    pub level: Level,
    pub demo: bool,
    pub points: [u8; 2],
    pub games: [u8; 2],
    pub target: u8,
    game_no: u8,
    pub phase: Phase,
    pub live: Live,
    pub ai: Opponent,
    pub trail: VecDeque<Vec3>,
    pub sfx: Vec<Sfx>,
    pub message: String,
    pub t: f32,
    /// Onde e quando a bola vai cruzar o seu plano (ajuda visual e robô da demonstração).
    pub crossing: Option<(f32, Vec3, Vec3)>,
    /// Caminho previsto da bola depois do quique do seu lado (tempo, posição).
    pub path: Vec<(f32, Vec3)>,
    /// Raio da raquete, em metros: o tamanho do acerto.
    pub radius: f32,
    pub contact: Option<Contact>,
    pub rally: u32,
    /// Bolas boas que vieram até você e quantas você devolveu.
    pub stats: (u32, u32, u32),
    /// Atraso entre a tela e a câmera, em segundos.
    pub lag: f64,
    /// Ajusta `lag` sozinho pelas passagens da bola.
    pub auto_lag: bool,
    lag_votes: [f32; 5],
    recent: VecDeque<Sample>,
    cross_rec: Option<(f32, Vec2)>,
    cross_seen: bool,
    lag_n: u32,
    /// Menor distância entre bola e raquete no último lance perdido, em metros.
    miss: Option<f32>,
    history: VecDeque<(f32, Live)>,
    clock: VecDeque<(f64, f32)>,
    prev: Option<Sample>,
    prev2: Option<Sample>,
    pending: Option<(f64, String)>,
    plan: Option<(f32, Vec3)>,
    ai_fail: bool,
    acc: f32,
    rng: u64,
    now: f64,
}

impl Level {
    fn table_pace(self) -> f32 {
        match self { Level::Easy => 0.72, Level::Normal => 0.85, Level::Hard => 1.0 }
    }
    fn table_radius(self) -> f32 {
        match self { Level::Easy => 0.15, Level::Normal => 0.12, Level::Hard => 0.095 }
    }
}

impl TableGame {
    pub fn new(level: Level, games: u8, demo: bool, seed: u64) -> TableGame {
        let mut g = TableGame {
            level, demo,
            points: [0; 2],
            games: [0; 2],
            target: games.max(1),
            game_no: 0,
            phase: Phase::Serve { wait: 1.0 },
            live: Live { ball: Ball::default(), hitter: 1, bounces: 0, net: false },
            ai: Opponent { side: 1.0, swing_t: 9.0, prep_t: 9.0, ..Default::default() },
            trail: VecDeque::new(),
            sfx: vec![],
            message: String::new(),
            t: 0.0,
            crossing: None,
            path: Vec::new(),
            radius: level.table_radius(),
            contact: None,
            rally: 0,
            stats: (0, 0, 0),
            lag: 0.0,
            auto_lag: false,
            lag_votes: [0.0; 5],
            recent: VecDeque::new(),
            cross_rec: None,
            cross_seen: false,
            lag_n: 0,
            miss: None,
            history: VecDeque::new(),
            clock: VecDeque::new(),
            prev: None,
            prev2: None,
            pending: None,
            plan: None,
            ai_fail: false,
            acc: 0.0,
            rng: seed | 1,
            now: 0.0,
        };
        g.start_serve();
        g
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }
    fn spread(&mut self, a: f32) -> f32 {
        (self.rand() * 2.0 - 1.0) * a
    }

    /// Dois saques cada; no 10 a 10, um cada.
    pub fn server(&self) -> usize {
        let total = (self.points[0] + self.points[1]) as usize;
        let base = self.game_no as usize;
        if total >= 20 { (total + base) % 2 } else { (total / 2 + base) % 2 }
    }

    pub fn your_serve(&self) -> bool {
        matches!(self.phase, Phase::Serve { .. }) && self.server() == 0
    }

    fn toss(&self) -> Vec3 {
        let y = TOP + 0.30 + (self.t * 3.0).sin().abs() * 0.10;
        if self.server() == 0 { vec3(0.15, y, PLANE) } else { vec3(self.ai.x, y, -PLANE) }
    }

    fn start_serve(&mut self) {
        self.phase = Phase::Serve { wait: if self.server() == 0 { 0.5 } else { 1.3 } };
        self.live = Live { ball: Ball { p: self.toss(), v: Vec3::ZERO, w: 0.0 }, hitter: 1 - self.server(), bounces: 0, net: false };
        self.history.clear();
        self.trail.clear();
        self.crossing = None;
        self.path.clear();
        self.plan = None;
        self.pending = None;
        self.miss = None;
        self.rally = 0;
        self.message = if self.your_serve() && !self.demo { "Seu saque: bata na bola".into() } else { String::new() };
    }

    // ------------------------------------------------------------- tempo

    fn game_at(&self, real: f64) -> Option<f32> {
        let i = self.clock.partition_point(|c| c.0 < real);
        if i == 0 || i >= self.clock.len() {
            return (i == self.clock.len() && i > 0 && real - self.clock[i - 1].0 < 0.02).then(|| self.clock[i - 1].1);
        }
        let (a, b) = (self.clock[i - 1], self.clock[i]);
        let f = ((real - a.0) / (b.0 - a.0).max(1e-9)) as f32;
        Some(a.1 + (b.1 - a.1) * f)
    }

    fn live_at(&self, g: f32) -> Option<Live> {
        let i = self.history.partition_point(|h| h.0 <= g);
        if i == self.history.len() {
            return self.history.back().filter(|h| g - h.0 < DT * 1.5).map(|h| h.1);
        }
        if i == 0 {
            return None;
        }
        let (a, b) = (self.history[i - 1], self.history[i]);
        let f = (g - a.0) / (b.0 - a.0).max(1e-6);
        let mut l = a.1;
        if b.1.hitter == a.1.hitter {
            l.ball.p = a.1.ball.p.lerp(b.1.ball.p, f);
        }
        Some(l)
    }

    // ------------------------------------------------------------- entrada

    /// `dt` real; `now` relógio do programa; `samples` posições novas da sua raquete.
    pub fn update(&mut self, dt: f32, now: f64, samples: &[Sample]) {
        self.now = now;
        let dt = dt.min(0.1) * self.level.table_pace();
        if let Some(c) = &mut self.contact {
            c.age += dt;
        }
        self.acc += dt;
        while self.acc >= DT {
            self.acc -= DT;
            self.tick();
        }
        self.clock.push_back((now, self.t));
        while self.clock.front().is_some_and(|c| now - c.0 > 1.5) {
            self.clock.pop_front();
        }
        // Depois de avançar: o histórico já cobre o instante de cada amostra.
        for &s in samples {
            self.sample(s);
        }
        if self.auto_lag {
            self.vote_lag();
        }
        if let Some((t0, why)) = self.pending.clone() {
            if now - t0 > GRACE {
                self.pending = None;
                self.award(1, &why);
            }
        }
        self.trail.push_back(self.live.ball.p);
        while self.trail.len() > 12 {
            self.trail.pop_front();
        }
    }

    fn sample(&mut self, s: Sample) {
        self.recent.push_back(s);
        while self.recent.len() > 40 {
            self.recent.pop_front();
        }
        let Some(p0) = self.prev.replace(s) else { return };
        let before = self.prev2.replace(p0);
        let dt = s.t - p0.t;
        if !(0.001..0.2).contains(&dt) {
            return;
        }
        let vel = (s.p - p0.p) / dt as f32;
        // Aceleração: a velocidade no instante exato do contato, não a média do intervalo.
        let accel = before
            .filter(|m| p0.t - m.t > 0.001 && p0.t - m.t < 0.2)
            .map(|m| (vel - (p0.p - m.p) / (p0.t - m.t) as f32) / ((s.t - m.t) * 0.5) as f32)
            .unwrap_or(Vec2::ZERO)
            .clamp_length_max(150.0);
        let at = |f: f32| {
            let mut x = s;
            x.p = p0.p.lerp(s.p, f);
            x.tilt = p0.tilt + (s.tilt - p0.tilt) * f;
            x.axis = p0.axis.lerp(s.axis, f).normalize_or(s.axis);
            x.forward = p0.forward + (s.forward - p0.forward) * f;
            x.reach = p0.reach + (s.reach - p0.reach) * f;
            (x, vel + accel * (f - 0.5) * dt as f32)
        };
        match self.phase {
            Phase::Serve { wait } if self.server() == 0 && wait <= 0.0 => {
                // Ponto do movimento da raquete mais perto da bola (golpe rápido "atravessa").
                let b = self.live.ball.p;
                let (q, seg) = (vec2(b.x, b.y), s.p - p0.p);
                let k = ((q - p0.p).dot(seg) / seg.length_squared().max(1e-9)).clamp(0.0, 1.0);
                let off = (q - (p0.p + seg * k)) / self.radius;
                if off.length() * self.radius < self.radius + R && (vel.length() > 0.5 || s.forward > 0.8) {
                    let (x, v) = at(k);
                    self.player_hit(self.t, b, Vec3::ZERO, x, v.clamp_length_max(1.6), off);
                }
            }
            Phase::Rally if self.live.hitter == 1 => {
                let (Some(g0), Some(g1)) = (self.game_at(p0.t - self.lag), self.game_at(s.t - self.lag)) else { return };
                let (Some(a), Some(b)) = (self.live_at(g0), self.live_at(g1)) else { return };
                if a.hitter != 1 || b.hitter != 1 {
                    return;
                }
                // A bola encontra a raquete onde ela está: o plano anda com o braço.
                let (pa, pb) = (paddle_plane(p0.reach), paddle_plane(s.reach));
                let (ga, gb) = (a.ball.p.z - pa, b.ball.p.z - pb);
                if !(ga < 0.0 && gb >= 0.0) {
                    return;
                }
                let f = ga / (ga - gb);
                let bp = a.ball.p.lerp(b.ball.p, f);
                if b.bounces == 0 {
                    return; // vinha para fora: nem precisa rebater
                }
                let (x, v) = at(f);
                let d = vec2(bp.x, bp.y).distance(x.p);
                if d < self.radius + R {
                    self.player_hit(g0 + (g1 - g0) * f, bp, a.ball.v, x, v, (vec2(bp.x, bp.y) - x.p) / self.radius);
                } else {
                    self.miss = Some(self.miss.map_or(d, |m| m.min(d)) - self.radius);
                }
            }
            _ => {}
        }
    }

    /// Tempo real em que o jogo estava no tempo de jogo `g`.
    fn real_at(&self, g: f32) -> Option<f64> {
        let i = self.clock.partition_point(|c| c.1 < g);
        if i == 0 || i >= self.clock.len() {
            return None;
        }
        let (a, b) = (self.clock[i - 1], self.clock[i]);
        let f = ((g - a.1) / (b.1 - a.1).max(1e-6)) as f64;
        Some(a.0 + (b.0 - a.0) * f)
    }

    fn paddle_at(&self, t: f64) -> Option<Vec2> {
        let i = self.recent.partition_point(|s| s.t < t);
        if i == 0 || i >= self.recent.len() {
            return None;
        }
        let (a, b) = (self.recent[i - 1], self.recent[i]);
        let f = ((t - a.t) / (b.t - a.t).max(1e-9)) as f32;
        Some(a.p.lerp(b.p, f))
    }

    /// A bola cruzou seu plano em `g`, no ponto `c`. Com qual atraso a raquete
    /// esteve mais perto dela? A cada 4 bolas, anda 10 ms para o melhor.
    fn vote_lag(&mut self) {
        let Some((g, c)) = self.cross_rec else { return };
        let Some(r) = self.real_at(g) else { return };
        if self.recent.back().is_none_or(|s| s.t < r + self.lag + 0.08) {
            return; // ainda faltam amostras
        }
        self.cross_rec = None;
        let ks = [-0.05, -0.025, 0.0, 0.025, 0.05];
        let mut d = [0.0f32; 5];
        for (i, k) in ks.iter().enumerate() {
            let Some(p) = self.paddle_at(r + self.lag + k) else { return };
            d[i] = p.distance(c);
        }
        // Só bolas que a pessoa tentou pegar contam.
        if d[2] > self.radius * 2.5 {
            return;
        }
        for i in 0..5 {
            self.lag_votes[i] += d[i];
        }
        self.lag_n += 1;
        if self.lag_n >= 4 {
            let v = self.lag_votes;
            let best = (0..5).min_by(|a, b| v[*a].total_cmp(&v[*b])).unwrap();
            if v[best] < v[2] - 0.06 {
                self.lag = (self.lag + if best < 2 { -0.01 } else { 0.01 }).clamp(0.0, 0.25);
            }
            self.lag_votes = [0.0; 5];
            self.lag_n = 0;
        }
    }

    /// Física do contato: reflexão na face inclinada mais a velocidade da raquete;
    /// o atrito com a borracha dá efeito. Depois, a ajuda da dificuldade.
    fn player_hit(&mut self, at: f32, bp: Vec3, ball_v: Vec3, s: Sample, vel: Vec2, off: Vec2) {
        let serve = matches!(self.phase, Phase::Serve { .. });
        let mut st = if serve { self.live } else { self.live_at(at).unwrap_or(self.live) };
        let from = vec3(bp.x, bp.y, if serve { PLANE } else { bp.z } - 0.005);
        let edge = off.length();
        let n = face_normal(s.tilt, s.axis, vel, bp.y, bp.x, s.signed);
        let vp = vec3(vel.x, vel.y, -s.forward);
        let speed = vp.length();
        let (mut v, mut w) = contact(ball_v, vp, n);
        self.message.clear();
        // Ajuda: até quanto fora da mesa a bola é puxada para dentro, e a chance de
        // salvar uma bola que ia na rede.
        let (margin, assist) = match self.level { Level::Easy => (0.9, 0.8), Level::Normal => (0.45, 0.5), Level::Hard => (0.15, 0.2) };
        let (land, time, ok, net) = landing(from, v, w);
        if serve {
            // Saque: a direção vem da raquete, mas sempre cai do outro lado.
            let power = (speed / 4.0).clamp(0.0, 0.6);
            let x = (bp.x * 0.3 + vel.x * 0.16 + n.x * 0.8).clamp(-0.6, 0.6);
            v = aim(from, vec2(x, -(0.6 + 0.6 * power)), 0.85 - 0.3 * power);
            w = 0.0;
        } else if !ok {
            let inside = vec2(land.x.clamp(-0.66, 0.66), land.y.clamp(-1.28, -0.25));
            let save = if net { self.rand() < assist } else { land.distance(inside) <= margin };
            if save {
                v = aim(from, inside, time.clamp(0.3, 1.3));
                w = 0.0;
            }
        }
        // Borda da raquete: a bola pode escapar.
        if edge > 0.75 && self.rand() < (edge - 0.75) * 1.8 {
            v = (v + vec3(self.spread(1.2), self.spread(1.0), 0.0)) * (0.7 + self.rand() * 0.5);
        }
        if !serve && n.y < -0.3 && vel.y < -1.2 && bp.y > TOP + 0.30 {
            self.message = "Smash!".into();
        }
        self.stats.2 += (!serve && landing(from, v, w).2) as u32;
        st.ball = Ball { p: from, v, w };
        st.hitter = 0;
        st.bounces = 0;
        st.net = false;
        self.live = st;
        self.phase = Phase::Rally;
        self.pending = None;
        self.miss = None;
        self.crossing = None;
        self.path.clear();
        self.rally += 1;
        self.stats.1 += !serve as u32;
        if !serve && !self.cross_seen {
            self.cross_seen = true;
            self.cross_rec = Some((at, vec2(bp.x, bp.y)));
        }
        self.contact = Some(Contact { off: edge.min(1.0), age: 0.0, speed, spin: w });
        self.sfx.push(Sfx::Hit((0.35 + speed / 8.0).min(1.0)));
        // Refaz o tempo desde o contato até agora.
        self.history.retain(|h| h.0 <= at);
        let mut g = at;
        while g + DT <= self.t {
            g += DT;
            if let Some(e) = self.live.ball.step() {
                self.event(e);
            }
            self.history.push_back((g, self.live));
        }
        self.plan_ai();
    }

    // ------------------------------------------------------------- adversário

    /// Onde a bola cruza o plano `z` depois de quicar uma vez do lado dele.
    /// Onde a bola vai passar pela profundidade `z` (para a ajuda visual).
    pub fn cross_at(&self, z: f32) -> Option<(f32, Vec3)> {
        self.path.windows(2).find(|w| w[0].1.z < z && w[1].1.z >= z).map(|w| {
            let f = (z - w[0].1.z) / (w[1].1.z - w[0].1.z);
            (w[0].0 + (w[1].0 - w[0].0) * f, w[0].1.lerp(w[1].1, f))
        })
    }

    fn predict_path(&self) -> Vec<(f32, Vec3)> {
        let mut b = self.live.ball;
        let mut out = Vec::new();
        let mut bounced = false;
        let mut t = self.t;
        for _ in 0..900 {
            match b.step() {
                Some(Ev::Table(k)) if k == side(PLANE) && !bounced => bounced = true,
                Some(_) => break,
                None => {}
            }
            t += DT;
            if bounced {
                out.push((t, b.p));
                if b.p.z > PLANE + 0.4 {
                    break;
                }
            }
        }
        out
    }

    fn cross(&self, plane: f32) -> Option<(f32, Vec3, Vec3)> {
        let mut b = self.live.ball;
        let s = side(plane);
        let mut bounces = 0;
        let mut t = 0.0;
        for _ in 0..900 {
            let o = b.p;
            let e = b.step();
            t += DT;
            match e {
                Some(Ev::Table(k)) if k == s => bounces += 1,
                Some(_) => return None,
                None => {}
            }
            if bounces >= 2 {
                return None;
            }
            if bounces == 1 && (o.z - plane) * (b.p.z - plane) <= 0.0 {
                return Some((self.t + t, b.p, b.v));
            }
        }
        None
    }

    fn plan_ai(&mut self) {
        self.plan = self.cross(-PLANE).filter(|(_, p, _)| p.y > TOP - 0.05 && p.y < TOP + 1.0).map(|(t, p, _)| (t, p));
        let e = match self.level { Level::Easy => 0.17, Level::Normal => 0.10, Level::Hard => 0.06 };
        self.ai_fail = self.rand() < e;
    }

    fn ai_hit(&mut self, serve: bool) {
        let from = vec3(self.live.ball.p.x, self.live.ball.p.y.max(TOP + 0.08), -PLANE + 0.005);
        let wide = match self.level { Level::Easy => 0.30, Level::Normal => 0.45, Level::Hard => 0.60 };
        let mut x = self.spread(wide);
        // Fundo da mesa: a bola sempre chega até o seu plano.
        let mut z = 0.85 + self.rand() * 0.4;
        let base = match self.level { Level::Easy => 0.80, Level::Normal => 0.66, Level::Hard => 0.54 };
        let mut time = base + if serve { 0.15 } else { self.rand() * 0.12 };
        if self.level == Level::Hard && self.rand() < 0.2 {
            time *= 0.78;
        }
        let fail = self.ai_fail && !serve;
        if fail {
            match (self.rand() * 3.0) as u8 {
                0 => z = 1.75,
                1 => x = 0.95 * x.signum(),
                _ => {}
            }
        }
        let mut v = aim(from, vec2(x, z), time);
        if fail && z < 1.7 && x.abs() < 0.9 {
            v.y *= 0.5;
        }
        self.live = Live { ball: Ball { p: from, v, w: 0.0 }, hitter: 1, bounces: 0, net: false };
        self.ai.swing_t = 0.0;
        self.ai.prep_t = 9.0;
        self.rally += 1;
        self.sfx.push(Sfx::Hit(0.5));
        self.crossing = self.cross(PLANE);
        self.path = self.predict_path();
        self.cross_seen = false;
        self.stats.0 += self.crossing.is_some() as u32;
        self.plan = None;
        if serve {
            self.phase = Phase::Rally;
            self.message.clear();
        }
    }

    // ------------------------------------------------------------- regras

    fn event(&mut self, e: Ev) {
        let rally = matches!(self.phase, Phase::Rally);
        match e {
            Ev::Table(_) => self.sfx.push(Sfx::Floor),
            Ev::Net => self.sfx.push(Sfx::Net),
            _ => {}
        }
        if !rally || self.pending.is_some() {
            return;
        }
        let l = &mut self.live;
        let (hitter, recv) = (l.hitter, 1 - l.hitter);
        match e {
            Ev::Net => l.net = true,
            Ev::Table(s) if s == hitter => {
                let why = if l.net { "Na rede" } else { "Não passou a rede" };
                self.lose(hitter, why);
            }
            Ev::Table(_) => {
                l.bounces += 1;
                if l.bounces >= 2 {
                    self.lose(recv, "Dois quiques");
                }
            }
            Ev::Floor | Ev::Gone => {
                if l.bounces == 0 {
                    let why = if l.net { "Na rede" } else { "Fora" };
                    self.lose(hitter, why);
                } else {
                    self.lose(recv, "Passou");
                }
            }
        }
    }

    fn lose(&mut self, team: usize, why: &str) {
        if team == 0 && self.live.hitter == 1 {
            // Você pode ter rebatido e a câmera ainda não contou: espera um pouco.
            self.pending = Some((self.now, why.into()));
        } else {
            self.award(1 - team, if team == 1 { if why == "Passou" || why == "Dois quiques" { "Ponto!" } else { why } } else { why });
        }
    }

    fn award(&mut self, team: usize, why: &str) {
        if !matches!(self.phase, Phase::Rally) {
            return;
        }
        let why = match (team, self.miss) {
            (1, Some(m)) if m > 0.0 && why == "Passou" => format!("Errou por {:.0} cm", (m * 100.0).max(1.0)),
            _ => why.to_string(),
        };
        self.points[team] += 1;
        let (a, b) = (self.points[team], self.points[1 - team]);
        let won = if a >= 11 && a >= b + 2 {
            self.points = [0; 2];
            self.games[team] += 1;
            self.game_no += 1;
            if self.games[team] >= self.target { Won::Match } else { Won::Game }
        } else {
            Won::Point
        };
        self.message = match won {
            Won::Point => why,
            Won::Game => if team == 0 { "Game seu!".into() } else { "Game dele".into() },
            Won::Match => String::new(),
        };
        self.sfx.push(match (won, team) {
            (Won::Point, 0) => Sfx::PointWon,
            (_, 0) => Sfx::GameWon,
            _ => Sfx::PointLost,
        });
        if team == 1 {
            self.ai.cheer = 1.6;
        }
        self.crossing = None;
        self.path.clear();
        self.plan = None;
        self.phase = Phase::Over { wait: if won == Won::Point { 1.4 } else { 2.6 }, won, team };
    }

    fn tick(&mut self) {
        self.t += DT;
        self.ai.swing_t += DT;
        self.ai.cheer = (self.ai.cheer - DT).max(0.0);
        match &mut self.phase {
            Phase::Serve { wait } => {
                *wait -= DT;
                let go = *wait <= 0.0;
                self.live.ball = Ball { p: self.toss(), v: Vec3::ZERO, w: 0.0 };
                if go && self.server() == 1 {
                    self.ai_hit(true);
                }
            }
            Phase::Over { wait, won, team } => {
                *wait -= DT;
                let (done, won, team) = (*wait <= 0.0, *won, *team);
                self.live.ball.step();
                if done {
                    if won == Won::Match {
                        self.phase = Phase::Finished { team };
                    } else {
                        self.start_serve();
                    }
                }
            }
            Phase::Finished { .. } => {}
            Phase::Rally => {
                let z0 = self.live.ball.p.z;
                if let Some(e) = self.live.ball.step() {
                    self.event(e);
                }
                let b = self.live.ball.p;
                if self.live.hitter == 1 && self.live.bounces >= 1 && z0 < PLANE && b.z >= PLANE && !self.cross_seen {
                    self.cross_seen = true;
                    self.cross_rec = Some((self.t, vec2(b.x, b.y)));
                }
            }
        }
        if matches!(self.phase, Phase::Rally) {
            if let Some((t, _)) = self.plan.filter(|p| self.t >= p.0 && self.live.hitter == 0) {
                let _ = t;
                self.plan = None;
                if (self.ai.x - self.live.ball.p.x).abs() < 0.30 {
                    self.ai_hit(false);
                }
            }
        }
        // O adversário corre para onde a bola vai passar.
        let goal = match self.plan {
            Some((t, p)) => {
                self.ai.prep_t = t - self.t;
                self.ai.side = if p.x <= self.ai.x { 1.0 } else { -1.0 };
                p.x
            }
            None => {
                self.ai.prep_t = 9.0;
                0.0
            }
        };
        let top = match self.level { Level::Easy => 2.4, Level::Normal => 3.0, Level::Hard => 3.8 };
        let want = ((goal - self.ai.x) * 8.0).clamp(-top, top);
        self.ai.vx += (want - self.ai.vx) * (DT * 14.0);
        self.ai.x = (self.ai.x + self.ai.vx * DT).clamp(-1.3, 1.3);
        if matches!(self.phase, Phase::Rally) {
            self.history.push_back((self.t, self.live));
            while self.history.front().is_some_and(|h| self.t - h.0 > KEEP) {
                self.history.pop_front();
            }
        }
    }
}

/// Jogador automático: mira onde a bola vai passar, com erro e atraso de câmera.
/// Serve para a demonstração do menu e para os testes.
pub struct Bot {
    pub p: Vec2,
    /// Erro fixo de posição, em metros.
    pub err: f32,
    /// Atraso de entrega das amostras, como uma câmera.
    pub delay: f64,
    queue: VecDeque<Sample>,
    rng: u32,
    aim: Vec2,
    goal: Vec2,
    last: f64,
    /// Escolhe ângulo e movimento para cada bola, como um jogador bom.
    pub smart: bool,
    tilt: f32,
    brush: f32,
    fwd: f32,
    swinging: bool,
    /// Avanço do braço (m) e se o robô mira onde a bola passa nessa profundidade.
    pub reach: f32,
    pub reads_depth: bool,
}

impl Bot {
    /// Avanço da raquete do robô, para a tela.
    pub fn forward(&self) -> f32 {
        if self.swinging { self.fwd } else { 0.0 }
    }

    pub fn new(err: f32, delay: f64) -> Bot {
        Bot { p: vec2(0.2, 1.0), err, delay, queue: VecDeque::new(), rng: 7, aim: Vec2::ZERO, goal: Vec2::ZERO, last: 0.0, smart: true, tilt: 0.35, brush: 0.0, fwd: 3.0, swinging: false, reach: REACH0, reads_depth: true }
    }

    /// Chamar a cada quadro; devolve as amostras que "chegaram" agora.
    pub fn step(&mut self, g: &TableGame, now: f64, dt: f32) -> Vec<Sample> {
        let mut rnd = || {
            self.rng = self.rng.wrapping_mul(1103515245).wrapping_add(12345);
            ((self.rng >> 8) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
        };
        let at_depth = (self.reads_depth && self.reach != REACH0).then(|| g.cross_at(paddle_plane(self.reach))).flatten();
        let crossing = match at_depth {
            Some((t, p)) => g.crossing.map(|c| (t, p, c.2)),
            None => g.crossing,
        };
        let (target, left) = match (g.phase, crossing) {
            (Phase::Serve { .. }, _) if g.server() == 0 => {
                let b = g.live.ball.p;
                (vec2(b.x, b.y), -((now * 1.3).fract() as f32 - 0.5) * 0.4)
            }
            (Phase::Rally, Some((t, p, _))) if g.live.hitter == 1 => (vec2(p.x, p.y), (t - g.t) / g.level.table_pace()),
            _ => (vec2(0.2, 1.0), 9.0),
        };
        if target.distance(self.goal) > 0.05 {
            let a = rnd() * std::f32::consts::PI;
            self.goal = target;
            self.aim = target + Vec2::from_angle(a) * self.err;
            if let (true, Some((_, p, v))) = (self.smart && g.live.hitter == 1, g.crossing) {
                // Testa ângulos e movimentos e fica com o que cai mais perto do fundo.
                let mut best = (f32::MAX, self.tilt, self.brush);
                for (brush, fwd) in [(-1.6, 2.0), (0.0, 0.0), (0.0, 1.5), (1.6, 1.0), (2.6, 2.0), (2.6, 3.5)] {
                    for k in 0..14 {
                        let tilt = k as f32 * 0.05;
                        let vp = vec3(1.2, brush, -fwd);
                        let n = face_normal(tilt, Vec2::Y, vec2(1.2, brush), p.y, p.x, false);
                        let (out, w) = contact(v, vp, n);
                        let (l, _, ok, _) = landing(vec3(p.x, p.y, PLANE - 0.005), out, w);
                        let cost = if ok { (l.y + 0.95).abs() } else { 9.0 };
                        if cost < best.0 {
                            best = (cost, tilt, brush);
                            self.fwd = fwd;
                        }
                    }
                }
                (self.tilt, self.brush) = (best.1, best.2);
            }
        }
        // Aproxima-se e, perto do contato, passa a raquete pela bola (~2 m/s).
        self.swinging = (-0.1..0.15).contains(&left);
        if self.swinging {
            self.p = self.aim + vec2(-left * 1.2, -left * self.brush);
        } else {
            self.p += (self.aim - self.p) * (dt * 14.0).min(1.0);
        }
        if now - self.last >= 1.0 / 30.0 {
            self.last = now;
            // Golpe de verdade: face aberta ~20° e raquete avançando para a mesa.
            let forward = if (-0.1..0.15).contains(&left) { self.fwd } else { 0.0 };
            self.queue.push_back(Sample { t: now, p: self.p, tilt: self.tilt, axis: Vec2::Y, forward, signed: false, reach: self.reach });
        }
        let mut out = vec![];
        while self.queue.front().is_some_and(|s| now - s.t >= self.delay) {
            out.push(self.queue.pop_front().unwrap());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mira_cai_no_alvo_com_arrasto() {
        for (from, to, t) in [
            (vec3(0.3, 1.0, PLANE), vec2(-0.5, -0.9), 0.8),
            (vec3(-0.6, 0.85, PLANE), vec2(0.5, -1.2), 0.45),
            (vec3(0.0, 1.0, -PLANE), vec2(0.2, 1.0), 0.9),
        ] {
            let v = aim(from, to, t);
            let (p, _, net) = first_bounce(from, v).expect("quica na mesa");
            assert!(vec2(p.x, p.z).distance(to) < 0.03, "caiu em {p} e não {to}");
            assert!(net > TOP + NET + R, "na rede: {net}");
        }
    }

    /// Partida inteira com o robô: `err` em metros, `delay` de câmera, `lag` informado ao jogo.
    fn play(level: Level, err: f32, delay: f64, lag: f64) -> (u32, u32, [u8; 2]) {
        play_with(level, err, delay, lag, true).0
    }

    /// Também devolve (devoluções que caíram na mesa, devoluções).
    fn play_with(level: Level, err: f32, delay: f64, lag: f64, smart: bool) -> ((u32, u32, [u8; 2]), (u32, u32)) {
        let mut g = TableGame::new(level, 1, false, 99);
        g.lag = lag;
        let mut bot = Bot::new(err, delay);
        bot.smart = smart;
        for i in 0..60 * 60 * 15 {
            let now = i as f64 / 60.0;
            let s = bot.step(&g, now, 1.0 / 60.0);
            g.update(1.0 / 60.0, now, &s);
            assert!(g.live.ball.p.is_finite());
            if g.stats.1 >= 60 || matches!(g.phase, Phase::Finished { .. }) {
                return ((g.stats.0, g.stats.1, g.games), (g.stats.2, g.stats.1));
            }
        }
        panic!("partida não terminou");
    }

    #[test]
    fn precisa_encostar_na_bola() {
        for (lv, err, delay, lag, min, max) in [
            (Level::Normal, 0.02, 0.0, 0.0, 0.9, 1.01),
            (Level::Normal, 0.03, 0.09, 0.0, 0.85, 1.01), // câmera atrasada: compensa sozinho
            (Level::Hard, 0.03, 0.09, 0.0, 0.8, 1.01),
            (Level::Normal, 0.20, 0.09, 0.0, 0.0, 0.1),   // raquete 20 cm fora: não volta
            (Level::Easy, 0.12, 0.09, 0.0, 0.85, 1.01),   // no fácil a raquete é maior
            (Level::Normal, 0.02, 0.09, 0.04, 0.0, 1.01), // compensação 40 ms errada
            (Level::Normal, 0.02, 0.09, 0.08, 0.0, 1.01), // 80 ms errada
        ] {
            let (c, h, games) = play(lv, err, delay, lag);
            let r = h as f32 / c.max(1) as f32;
            println!("{lv:?}, erro {:.0} cm, câmera {:.0} ms, compensação errada {:.0} ms: {h}/{c} = {:.0}%, games {games:?}", err * 100.0, delay * 1000.0, lag * 1000.0, r * 100.0);
            assert!(c >= 8 && r >= min && r <= max, "{r}");
        }
    }

    /// A profundidade importa: com o braço esticado a bola é pega antes, mais alta ou
    /// mais baixa. Quem mira onde ela passa nessa profundidade acerta; quem mira onde
    /// ela passaria no plano de sempre erra mais.
    #[test]
    fn profundidade_do_braco_conta() {
        let run = |reach: f32, reads: bool| {
            let mut g = TableGame::new(Level::Hard, 1, false, 99);
            g.lag = 0.0;
            let mut bot = Bot::new(0.02, 0.0);
            bot.reach = reach;
            bot.reads_depth = reads;
            for i in 0..60 * 60 * 15 {
                let now = i as f64 / 60.0;
                let s = bot.step(&g, now, 1.0 / 60.0);
                g.update(1.0 / 60.0, now, &s);
                if g.stats.1 >= 40 || matches!(g.phase, Phase::Finished { .. }) {
                    break;
                }
            }
            g.stats.1 as f32 / g.stats.0.max(1) as f32
        };
        let (near, far_ok, far_blind) = (run(REACH0, true), run(0.62, true), run(0.62, false));
        println!("braço normal: {:.0}%, esticado mirando certo: {:.0}%, esticado mirando no plano de sempre: {:.0}%", near * 100.0, far_ok * 100.0, far_blind * 100.0);
        assert!(near > 0.8 && far_ok > 0.8, "{near} {far_ok}");
        assert!(far_blind < far_ok - 0.2, "{far_blind}");
    }

    /// O ângulo importa: quem ajusta a face para cada bola acerta a mesa; quem segura
    /// sempre o mesmo ângulo erra muito mais, principalmente no Difícil.
    #[test]
    fn angulo_da_face_decide_onde_cai() {
        for lv in [Level::Easy, Level::Normal, Level::Hard] {
            let (_, (good_s, n_s)) = play_with(lv, 0.02, 0.09, 0.0, true);
            let (_, (good_f, n_f)) = play_with(lv, 0.02, 0.09, 0.0, false);
            let (rs, rf) = (good_s as f32 / n_s.max(1) as f32, good_f as f32 / n_f.max(1) as f32);
            println!("{lv:?}: ângulo certo {good_s}/{n_s} = {:.0}% na mesa; ângulo fixo {good_f}/{n_f} = {:.0}%", rs * 100.0, rf * 100.0);
            assert!(rs >= 0.85, "{lv:?}: {rs}");
            if lv == Level::Hard {
                assert!(rf < 0.6, "ângulo fixo não deveria bastar no difícil: {rf}");
            }
        }
    }

    /// Compensação errada em 80 ms: o jogo descobre o atraso certo sozinho.
    #[test]
    fn atraso_se_calibra_sozinho() {
        let mut g = TableGame::new(Level::Normal, 3, false, 99);
        g.lag = 0.08;
        g.auto_lag = true;
        let mut bot = Bot::new(0.02, 0.09);
        for i in 0..60 * 240 {
            let now = i as f64 / 60.0;
            let s = bot.step(&g, now, 1.0 / 60.0);
            g.update(1.0 / 60.0, now, &s);
            if matches!(g.phase, Phase::Finished { .. }) {
                break;
            }
        }
        println!("compensação começou em 80 ms e terminou em {:.0} ms", g.lag * 1000.0);
        assert!(g.lag < 0.03, "{}", g.lag);
    }

    #[test]
    fn golpe_atrasado_volta_no_tempo() {
        // A câmera manda o golpe depois que a bola já passou: ainda vale.
        let (c, h, _) = play(Level::Normal, 0.02, 0.22, 0.0);
        assert!(h as f32 >= c as f32 * 0.85, "{h}/{c}");
    }

    #[test]
    fn placar_ate_onze_com_dois_de_vantagem() {
        let mut g = TableGame::new(Level::Normal, 2, true, 3);
        g.phase = Phase::Rally;
        g.points = [10, 10];
        g.award(0, "x");
        g.phase = Phase::Rally;
        assert_eq!(g.points, [11, 10]);
        assert_eq!(g.server(), 1);
        g.award(0, "x");
        assert_eq!((g.points, g.games), ([0, 0], [1, 0]));
    }
}
#[cfg(test)]
mod demo_tests {
    use super::*;
    #[test]
    fn demonstracao_do_menu_joga_sozinha() {
        let mut g = TableGame::new(Level::Normal, 9, true, 12345);
        let mut bot = Bot::new(0.03, 0.0);
        let mut now = 5.0;
        for i in 0..60 * 40 {
            let dt = if i % 3 == 0 { 0.045 } else { 0.03 };
            now += dt as f64;
            let s = bot.step(&g, now, dt);
            g.update(dt, now, &s);
            if i % 120 == 0 {
                println!("t={:.1} fase={:?} srv={} placar={:?} stats={:?} bot={:?} cross={:?}", now, g.phase, g.server(), g.points, g.stats, bot.p, g.crossing.map(|c| c.1));
            }
        }
        assert!(g.stats.1 >= g.stats.0 * 8 / 10 && g.stats.0 > 10, "{:?}", g.stats);
    }
}
#[cfg(test)]
mod stroke_tests {
    use super::*;
    /// Quais golpes simples funcionam contra uma bola típica do adversário.
    #[test]
    fn tabela_de_golpes() {
        let mut g = TableGame::new(Level::Normal, 1, true, 4);
        for _ in 0..400 {
            g.update(1.0 / 60.0, 0.0, &[]);
        }
        for (name, ball_vy) in [("bola subindo", 1.2), ("bola no alto", 0.0), ("bola caindo", -1.2)] {
            let p = vec3(0.1, 1.1, PLANE - 0.005);
            let bv = vec3(0.0, ball_vy, 4.5);
            for (stroke, tilt, brush, fwd) in [
                ("bloqueio reto", 0.0, 0.0, 0.0),
                ("bloqueio aberto 15°", 0.26, 0.0, 0.0),
                ("empurrar reto 1,5 m/s", 0.0, 0.0, 1.5),
                ("aberta 15° + 1,5 m/s", 0.26, 0.0, 1.5),
                ("bloqueio fechado 30°", 0.52, 2.0, 0.0),
                ("empurrar reto 3 m/s", 0.0, 0.0, 3.0),
                ("aberta 20° + 3 m/s", 0.35, 0.0, 3.0),
                ("topspin: fechada 25°, sobe 2,5 + 4 m/s", 0.44, 2.5, 4.0),
                ("corte: aberta 35°, desce 1,5 + 2 m/s", 0.61, -1.5, 2.0),
            ] {
                let n = face_normal(tilt, Vec2::Y, vec2(0.0, brush), p.y, p.x, false);
                let (v, w) = contact(bv, vec3(0.0, brush, -fwd), n);
                let (l, _, ok, net) = landing(p, v, w);
                println!("{name:13} | {stroke:38} -> {} z={:.2}", if ok { "NA MESA" } else if net { "rede/curta" } else { "fora" }, l.y);
            }
        }
    }
}
#[cfg(test)]
mod grid_tests {
    use super::*;
    #[test]
    fn faixas_que_funcionam() {
        for (name, vy, y) in [("subindo", 1.2, 1.0), ("alto", 0.0, 1.1), ("caindo", -1.2, 1.0)] {
            let bv = vec3(0.0, vy, 4.5);
            let p = vec3(0.1, y, PLANE - 0.005);
            for (fam, brush) in [("parado", 0.0), ("sobe 2", 2.0), ("sobe 3,5", 3.5), ("desce 2", -2.0)] {
                let mut ok = vec![];
                for ti in 0..10 {
                    for fi in 0..6 {
                        let (tilt, fwd) = (ti as f32 * 0.087, fi as f32);
                        let n = face_normal(tilt, Vec2::Y, vec2(0.0, brush), p.y, p.x, false);
                        let (v, w) = contact(bv, vec3(0.0, brush, -fwd), n);
                        if landing(p, v, w).2 {
                            ok.push(format!("{}°/{}", ti * 5, fi));
                        }
                    }
                }
                println!("bola {name:8} raquete {fam:9}: {}", ok.join(" "));
            }
        }
    }
}
