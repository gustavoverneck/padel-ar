//! Cena 3D: quadra, plateia e bonecos articulados.

pub mod mesh;
pub mod table;
pub mod ui;

use crate::game::court::*;
use crate::game::{Game, Phase, Player, PlayerInput};
use macroquad::prelude::*;
use mesh::Builder;

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}
pub const SKY: Color = rgb(92, 178, 246);
const COURT: Color = rgb(58, 132, 222);
const COURT_IN: Color = rgb(74, 150, 236);
const APRON: Color = rgb(96, 196, 120);
const GRASS: Color = rgb(134, 214, 116);
const LINE: Color = rgb(255, 255, 255);
const SKIN: [Color; 4] = [rgb(248, 206, 170), rgb(176, 120, 82), rgb(250, 214, 184), rgb(218, 164, 120)];
const HAIR: [Color; 4] = [rgb(74, 48, 34), rgb(34, 28, 30), rgb(232, 180, 80), rgb(150, 70, 40)];
const SHIRT: [Color; 4] = [rgb(240, 90, 70), rgb(255, 196, 60), rgb(90, 80, 200), rgb(60, 180, 170)];

pub struct Scene {
    still: Builder,
    opaque: Builder,
    clear: Builder,
    stride: [f32; 4],
    /// Profundidade suavizada: cotovelo, punho e raquete; cotovelo e punho livres.
    depth: [f32; 5],
    crowd: Vec<(Vec3, Color, Color, f32)>,
    table_still: Option<Builder>,
    /// Raquete de pingue-pongue em vez da de padel.
    paddle_style: bool,
    paddle_z: f32,
    pub cam: Vec3,
    pub shirt: Color,
    pub racket_color: Color,
}

impl Scene {
    pub fn new() -> Scene {
        let mut s = Scene {
            still: Builder::default(),
            opaque: Builder::default(),
            clear: Builder::unlit(),
            stride: [0.0; 4],
            depth: [0.1; 5],
            crowd: vec![],
            table_still: None,
            paddle_style: false,
            paddle_z: 0.0,
            cam: vec3(0.0, 5.6, 17.4),
            shirt: SHIRT[0],
            racket_color: rgb(225, 60, 60),
        };
        s.build_still();
        s
    }

    fn build_still(&mut self) {
        let m = &mut self.still;
        m.gradient(160.0, -0.5, 19.0, -72.0, rgb(222, 243, 255), SKY);
        m.floor(0.0, -20.0, 160.0, 110.0, -0.06, GRASS);
        m.floor(0.0, 0.0, 17.0, 27.0, -0.03, APRON);
        m.floor(0.0, 0.0, HALF_W * 2.0, HALF_L * 2.0, 0.0, COURT);
        m.floor(0.0, 0.0, HALF_W * 2.0, SERVICE * 2.0, 0.004, COURT_IN);
        for s in [-1.0, 1.0] {
            m.floor(0.0, s * SERVICE, HALF_W * 2.0, 0.07, 0.010, LINE);
        }
        m.floor(0.0, 0.0, 0.07, SERVICE * 2.0 + 0.4, 0.010, LINE);

        // Rede: faixa branca, malha e postes.
        m.cube(vec3(0.0, NET_H - 0.03, 0.0), vec3(HALF_W * 2.0, 0.07, 0.03), LINE);
        for s in [-1.0, 1.0] {
            m.tube(vec3(s * HALF_W, 0.0, 0.0), vec3(s * HALF_W, 1.05, 0.0), 0.05, 0.05, rgb(70, 80, 100), 8);
        }

        // Estrutura: laterais e fundo distante. O fundo perto da câmera fica aberto.
        let post = rgb(52, 78, 120);
        let rail = |m: &mut Builder, a: Vec3, b: Vec3| m.tube(a, b, 0.035, 0.035, post, 6);
        for s in [-1.0, 1.0] {
            let x = s * (HALF_W + 0.04);
            for i in 0..=10 {
                let z = -HALF_L + 2.0 * i as f32;
                let h = if z.abs() >= SIDE_TALL { BACK_H } else { SIDE_H };
                rail(m, vec3(x, 0.0, z), vec3(x, h, z));
            }
            rail(m, vec3(x, SIDE_H, -SIDE_TALL), vec3(x, SIDE_H, SIDE_TALL));
            for (a, b) in [(-HALF_L, -SIDE_TALL), (SIDE_TALL, HALF_L)] {
                rail(m, vec3(x, BACK_H, a), vec3(x, BACK_H, b));
            }
        }
        let z = -HALF_L - 0.04;
        for i in 0..=5 {
            let x = -HALF_W + 2.0 * i as f32;
            rail(m, vec3(x, 0.0, z), vec3(x, BACK_H, z));
        }
        rail(m, vec3(-HALF_W, BACK_H, z), vec3(HALF_W, BACK_H, z));
        rail(m, vec3(-HALF_W, 3.0, z), vec3(HALF_W, 3.0, z));

        // Arquibancada ao fundo.
        for i in 0..5 {
            let (y, z) = (0.35 + 0.7 * i as f32, -15.2 - 1.25 * i as f32);
            m.cube(vec3(0.0, y - 0.1, z), vec3(24.0, 0.9, 1.25), if i % 2 == 0 { rgb(236, 240, 246) } else { rgb(214, 224, 238) });
        }
        m.cube(vec3(0.0, 0.5, -14.2), vec3(24.4, 1.0, 0.15), rgb(250, 168, 60));
        let mut r = 12345u32;
        let mut rnd = move || {
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            (r >> 16) as f32 / 65535.0
        };
        let tops = [rgb(245, 110, 100), rgb(255, 205, 90), rgb(110, 190, 250), rgb(150, 220, 130), rgb(245, 245, 250), rgb(200, 140, 230)];
        for i in 0..5 {
            for k in 0..19 {
                if rnd() < 0.2 {
                    continue;
                }
                let p = vec3(-11.2 + k as f32 * 1.24 + rnd() * 0.3, 0.72 + 0.7 * i as f32, -15.1 - 1.25 * i as f32);
                self.crowd.push((p, tops[(rnd() * 5.99) as usize], SKIN[(rnd() * 3.99) as usize], rnd() * 6.28));
            }
        }
        // Árvores redondas e morros.
        for i in 0..22 {
            let a = i as f32 / 21.0;
            let x = -46.0 + a * 92.0;
            if x.abs() < 14.0 {
                continue;
            }
            let (z, h) = (-16.0 - rnd() * 18.0, 2.2 + rnd() * 1.6);
            m.tube(vec3(x, 0.0, z), vec3(x, h, z), 0.22, 0.18, rgb(150, 108, 76), 6);
            let g = if i % 2 == 0 { rgb(92, 184, 92) } else { rgb(112, 200, 100) };
            m.ball(vec3(x, h + 1.0, z), [Vec3::X * 1.5, Vec3::Y * 1.7, Vec3::Z * 1.5], g, 12);
        }
        for (x, w, h, c) in [(-38.0, 26.0, 9.0, rgb(120, 200, 140)), (8.0, 34.0, 7.5, rgb(132, 208, 150)), (46.0, 24.0, 10.0, rgb(112, 194, 140))] {
            m.ball(vec3(x, -1.0, -62.0), [Vec3::X * w, Vec3::Y * h, Vec3::Z * 8.0], c, 24);
        }
    }

    /// `live`: braços do jogador guiados pela câmera (ou mouse).
    /// `detail` false corta plateia e reduz polígonos.
    pub fn draw(&mut self, g: &Game, live: Option<&PlayerInput>, dt: f32, detail: bool, target: Option<RenderTarget>) {
        let me = g.players[0].p;
        let want = vec3(me.x * 0.30, 5.6, 17.4);
        self.cam = self.cam.lerp(want, (dt * 3.0).min(1.0));
        let eye = self.cam;
        self.opaque.clear();
        self.clear.clear();

        if detail {
            let joy = if matches!(g.phase, Phase::Over { .. } | Phase::Finished { .. }) { 1.0 } else { 0.12 };
            for &(p, top, skin, ph) in &self.crowd {
                let y = (g.t * (6.0 + ph * 0.4) + ph).sin().max(0.0) * 0.28 * joy;
                let q = p + vec3(0.0, y, 0.0);
                self.opaque.tube(q, q + vec3(0.0, 0.5, 0.0), 0.24, 0.15, top, 6);
                self.opaque.sphere(q + vec3(0.0, 0.68, 0.0), 0.2, skin, 8);
            }
        }
        for i in (0..4).filter(|&i| g.playing(i)) {
            self.character(g.players[i], i, g.t, g.right_handed, if i == 0 { live } else { None }, dt, detail);
        }

        // Bola, sombra e rastro.
        let b = g.ball.p;
        self.opaque.sphere(b, BALL_R * 1.15, rgb(226, 255, 60), 12);
        let hgt = (b.y / 4.0).min(1.0);
        let k = Color::new(0.02, 0.08, 0.2, 0.42 * (1.0 - hgt * 0.5));
        let r = 0.11 + 0.10 * hgt;
        self.clear.disc(vec3(b.x, 0.022, b.z), Vec3::X * r, Vec3::Z * r, k, k, 12);
        if g.ball.v.length() > 5.0 {
            let side = (eye - b).cross(g.ball.v).normalize_or_zero();
            let n = g.trail.len();
            for i in 1..n {
                let (p, q) = (g.trail[i - 1], g.trail[i]);
                if p.distance(q) > 1.5 {
                    continue;
                }
                let f = i as f32 / n as f32;
                let w = side * BALL_R * f;
                let c = Color::new(1.0, 1.0, 0.75, 0.5 * f * f);
                self.clear.quad([p - w, p + w, q + w, q - w], Vec3::Y, c);
            }
        }

        // Anel que fecha no instante ideal do golpe.
        if let (Some(p), false) = (g.plan.filter(|p| p.who == 0), g.demo) {
            let left = (p.t - g.t) / g.level.pace();
            if left > -0.1 {
                let c = if left < 0.16 { Color::new(1.0, 0.95, 0.2, 0.95) } else { Color::new(1.0, 1.0, 1.0, 0.65) };
                let at = vec3(p.p.x, 0.03, p.p.z);
                self.clear.ring(at, 0.30, 0.06, c, 24);
                self.clear.ring(at, 0.30 + left.max(0.0) * 1.3, 0.05, c, 24);
            }
        }

        // Vidro por último, do fundo para a frente.
        let glass = Color::new(0.72, 0.90, 1.0, 0.16);
        let net = Color::new(0.10, 0.16, 0.30, 0.34);
        let z = -HALF_L - 0.02;
        self.clear.quad([vec3(-HALF_W, 0.0, z), vec3(HALF_W, 0.0, z), vec3(HALF_W, BACK_H, z), vec3(-HALF_W, BACK_H, z)], Vec3::Z, glass);
        for s in [-1.0, 1.0] {
            let x = s * HALF_W;
            for (a, b, h) in [(-HALF_L, -SIDE_TALL, BACK_H), (-SIDE_TALL, SIDE_TALL, SIDE_H), (SIDE_TALL, HALF_L, BACK_H)] {
                self.clear.quad([vec3(x, 0.0, a), vec3(x, 0.0, b), vec3(x, h, b), vec3(x, h, a)], Vec3::X, glass);
            }
        }
        self.clear.quad([vec3(-HALF_W, 0.0, 0.0), vec3(HALF_W, 0.0, 0.0), vec3(HALF_W, NET_H, 0.0), vec3(-HALF_W, NET_H, 0.0)], Vec3::Z, net);

        set_camera(&Camera3D {
            position: eye,
            target: vec3(eye.x * 0.55, 0.9, -1.0),
            up: Vec3::Y,
            fovy: 40f32.to_radians(),
            z_near: 1.0,
            z_far: 150.0,
            render_target: target,
            ..Default::default()
        });
        self.still.draw();
        self.opaque.draw();
        self.clear.draw();
        set_default_camera();
    }

    #[allow(clippy::too_many_arguments)]
    fn character(&mut self, pl: Player, i: usize, t: f32, right_handed: bool, live: Option<&PlayerInput>, dt: f32, detail: bool) {
        let paddle = self.paddle_style;
        let seg = if detail { 12 } else { 8 };
        let f = if i < 2 { -Vec3::Z } else { Vec3::Z }; // para onde olha
        let r = f.cross(Vec3::Y); // direita do boneco
        let shirt = if i == 0 { self.shirt } else { SHIRT[i] };
        let (skin, hair) = (SKIN[i], HAIR[i]);
        let shorts = if i < 2 { rgb(48, 60, 92) } else { rgb(244, 244, 250) };

        let speed = pl.v.length();
        self.stride[i] += speed * dt * 4.4;
        let hop = if pl.cheer > 0.0 { (t * 9.0).sin().abs() * 0.22 } else { 0.0 };
        let bob = (self.stride[i] * 2.0).sin().abs() * 0.035 * (speed / 3.0).min(1.0) + (t * 2.5 + i as f32).sin() * 0.008;
        let base = pl.p + vec3(0.0, hop, 0.0);
        let lean = pl.v * 0.028;
        let up = Vec3::Y;

        let sh = Color::new(0.02, 0.08, 0.2, 0.36);
        let sh0 = Color::new(0.02, 0.08, 0.2, 0.0);
        self.clear.disc(vec3(pl.p.x, 0.018, pl.p.z), Vec3::X * 0.50, Vec3::Z * 0.40, sh, sh0, 16);

        let m = &mut self.opaque;
        // Pernas.
        let hip = base + up * (0.66 + bob);
        let amp = (speed / 3.5).min(1.0);
        for s in [-1.0, 1.0] {
            let ph = (self.stride[i] + if s > 0.0 { 0.0 } else { std::f32::consts::PI }).sin_cos();
            let run = if speed > 0.1 { pl.v / speed } else { f };
            let foot = base + r * s * 0.17 + run * ph.0 * 0.27 * amp + up * (0.07 + ph.1.max(0.0) * 0.15 * amp) + f * 0.04;
            let h = hip + r * s * 0.12;
            let knee = (h + foot) * 0.5 + f * (0.05 + 0.08 * amp);
            m.limb(h, knee, 0.115, 0.085, shorts, seg);
            m.limb(knee, foot + up * 0.04, 0.066, 0.055, skin, seg);
            m.ball(foot + f * 0.05, [r * 0.085, up * 0.07, f * 0.145], rgb(250, 250, 252), seg);
        }
        // Tronco em forma de sino.
        let chest = base + up * (1.10 + bob) + lean;
        m.ball(hip + up * 0.02, [r * 0.205, up * 0.14, f * 0.165], shorts, seg);
        m.tube(hip + up * 0.02, chest, 0.215, 0.175, shirt, seg);
        m.ball(chest, [r * 0.185, up * 0.12, f * 0.165], shirt, seg);

        // Cabeça grande.
        let head = base + up * (1.49 + bob) + lean * 1.5;
        m.tube(chest, head, 0.07, 0.07, skin, 8);
        m.ball(head, [r * 0.255, up * 0.27, f * 0.25], skin, seg + 4);
        m.ball(head - f * 0.035 + up * 0.045, [r * 0.272, up * 0.262, f * 0.248], hair, seg + 4);
        m.tube(head + up * 0.075, head + up * 0.125, 0.277, 0.272, if i == 0 { rgb(255, 255, 255) } else { shirt }, 18);
        match i {
            1 => m.sphere(head - f * 0.30 + up * 0.08, 0.10, hair, 10), // coque
            3 => m.sphere(head + up * 0.28, 0.09, hair, 10),
            _ => {}
        }
        for s in [-1.0, 1.0] {
            m.sphere(head + r * s * 0.255 - up * 0.02, 0.05, skin, 8);
            let eye = head + f * 0.238 + r * s * 0.088 - up * 0.012;
            m.ball(eye, [r * 0.024, up * 0.042, f * 0.02], rgb(40, 34, 40), 8);
        }
        m.ball(head + f * 0.245 - up * 0.07, [r * 0.026, up * 0.022, f * 0.03], skin, 8);
        m.ball(head + f * 0.222 - up * 0.135, [r * 0.06, up * 0.016, f * 0.02], rgb(190, 70, 70), 8);

        // Braços. Coordenadas locais: (direita, cima, frente), a partir do peito.
        let hand_s = if i == 0 && !right_handed { -1.0 } else { 1.0 };
        let world = |v: Vec3| chest + r * v.x + up * v.y + f * v.z;
        let smooth = (dt * 22.0).min(1.0);
        let dz = &mut self.depth;
        // A câmera só vê x e y. O comprimento do osso é fixo, então o quanto ele
        // aparece encurtado diz o quanto aponta para a frente.
        let mut bone = |from: Vec3, to: Vec2, len: f32, k: usize| {
            let d = (to - vec2(from.x, from.y)).clamp_length_max(len);
            let z = (len * len - d.length_squared()).max(0.0).sqrt() * 0.85;
            dz[k] += (z - dz[k]) * smooth;
            let v = vec3(d.x, d.y, dz[k]);
            from + v.normalize_or(Vec3::Z) * len
        };
        const ARM: f32 = 0.295;
        let col = if i == 0 { self.racket_color } else { [RED, rgb(40, 44, 60), rgb(250, 140, 40), rgb(130, 70, 200)][i] };
        let s1 = vec3(hand_s * 0.2, 0.02, 0.0);
        match live.map(|l| (l.racket, l.main_arm)) {
            Some((Some(rk), Some((elbow, wrist)))) => {
                let e = bone(s1, elbow * TORSO, ARM, 0);
                let h = bone(e, wrist * TORSO, ARM, 1);
                let t = bone(h, rk * TORSO, 0.35, 2);
                arm_bones(m, world(s1), world(e), world(h), shirt, skin, seg);
                racket(m, world(h), (world(t) - world(h)).normalize_or_zero(), f, col, paddle);
            }
            other => {
                let (grip, tip) = match other.and_then(|o| o.0) {
                    Some(rk) => {
                        let q = (rk * TORSO).clamp_length_max(1.02);
                        let z = (1.02f32.powi(2) - q.length_squared()).max(0.0).sqrt() * 0.62;
                        let t = vec3(q.x, q.y, z);
                        let d = (t - s1).normalize_or(Vec3::Z);
                        (t - d * 0.36, t)
                    }
                    None => arm_pose(&pl, t),
                };
                let shoulder = world(s1);
                let hand = shoulder + (world(grip) - shoulder).clamp_length_max(0.58);
                arm(m, shoulder, hand, -up * 0.8 + r * hand_s * 0.5 - f * 0.3, shirt, skin, seg);
                racket(m, hand, (world(tip) - hand).normalize_or_zero(), f, col, paddle);
            }
        }

        let s2 = vec3(-hand_s * 0.2, 0.02, 0.0);
        if let Some((elbow, wrist)) = live.and_then(|l| l.free_arm) {
            let e = bone(s2, elbow * TORSO, ARM, 3);
            let h = bone(e, wrist * TORSO, ARM, 4);
            arm_bones(m, world(s2), world(e), world(h), shirt, skin, seg);
        } else {
            let free = if pl.cheer > 0.0 { vec3(-0.4 * hand_s, 0.48, 0.1) } else { vec3(-0.34 * hand_s, -0.26, 0.26) };
            let s2 = world(s2);
            let h2 = s2 + (world(free) - s2).clamp_length_max(0.56);
            arm(m, s2, h2, -up * 0.8 - r * hand_s * 0.5 - f * 0.3, shirt, skin, seg);
        }
    }
}

/// Metros do boneco por tronco do jogador.
const TORSO: f32 = 0.52;

/// Braço com cotovelo: dois segmentos de comprimento fixo.
fn arm(m: &mut Builder, s: Vec3, h: Vec3, bend: Vec3, shirt: Color, skin: Color, seg: usize) {
    const L: f32 = 0.295;
    let d = h - s;
    let n = d.normalize_or_zero();
    let out = (bend - n * bend.dot(n)).normalize_or_zero();
    let e = (s + h) * 0.5 + out * (L * L - d.length_squared() * 0.25).max(0.0).sqrt();
    arm_bones(m, s, e, h, shirt, skin, seg);
}

fn arm_bones(m: &mut Builder, s: Vec3, e: Vec3, h: Vec3, shirt: Color, skin: Color, seg: usize) {
    m.limb(s, s.lerp(e, 0.6), 0.078, 0.07, shirt, seg);
    m.limb(s.lerp(e, 0.5), e, 0.05, 0.048, skin, 8);
    m.limb(e, h, 0.048, 0.042, skin, 8);
    m.sphere(h, 0.062, skin, 10);
}

/// Raquete de padel: cabo curto, cabeça grossa e furada.
fn racket(m: &mut Builder, hand: Vec3, dir: Vec3, facing: Vec3, c: Color, paddle: bool) {
    if dir == Vec3::ZERO {
        return;
    }
    let side = dir.cross(facing);
    let side = if side.length() < 0.2 { dir.cross(Vec3::Y) } else { side }.normalize_or_zero();
    let n = side.cross(dir).normalize_or_zero();
    if paddle {
        // Pingue-pongue: cabo de madeira e cabeça redonda e fina.
        m.tube(hand - dir * 0.05, hand + dir * 0.06, 0.018, 0.02, rgb(196, 150, 100), 8);
        let c0 = hand + dir * 0.15;
        m.ball(c0, [side * 0.078, n * 0.008, dir * 0.082], rgb(196, 150, 100), 16);
        for s in [-1.0, 1.0] {
            m.disc(c0 + n * s * 0.0085, side * 0.075, dir * 0.079, if s > 0.0 { c } else { rgb(30, 30, 36) }, if s > 0.0 { c } else { rgb(30, 30, 36) }, 18);
        }
        return;
    }
    m.tube(hand - dir * 0.07, hand + dir * 0.14, 0.022, 0.022, rgb(50, 50, 60), 8);
    let c0 = hand + dir * 0.35;
    for s in [-1.0, 1.0] {
        m.tube(hand + dir * 0.10, hand + dir * 0.23 + side * s * 0.09, 0.016, 0.02, c, 6);
    }
    let (a, b, t) = (side * 0.155, dir * 0.175, n * 0.024);
    m.ball(c0, [a * 1.04, t * 1.0, b * 1.04], rgb(246, 246, 250), 18);
    let face = c;
    for s in [-1.0, 1.0] {
        let o = c0 + t * s * 1.05;
        m.disc(o, a * 0.9, b * 0.9, face, face, 18);
        for (x, y) in [(0.0, 0.0), (0.38, 0.0), (-0.38, 0.0), (0.0, 0.38), (0.0, -0.38), (0.3, 0.3), (-0.3, 0.3), (0.3, -0.3), (-0.3, -0.3)] {
            let d = rgb(60, 40, 60);
            m.disc(o + t * s * 0.12 + a * x + b * y, a * 0.07, b * 0.06, d, d, 6);
        }
    }
}

/// Animação de golpe para quem não é guiado pela câmera: (punho, cabeça da raquete).
fn arm_pose(p: &Player, t: f32) -> (Vec3, Vec3) {
    let s = p.side;
    let idle = (vec3(0.22, -0.10, 0.34), vec3(0.05, 0.16, 0.50));
    let back = (vec3(s * 0.48, 0.06, -0.24), vec3(s * 0.62, 0.34, -0.46));
    let contact = (vec3(s * 0.44, -0.06, 0.34), vec3(s * 0.78, -0.02, 0.46));
    let follow = (vec3(-s * 0.18, 0.22, 0.44), vec3(-s * 0.44, 0.46, 0.44));
    let mix = |a: (Vec3, Vec3), b: (Vec3, Vec3), k: f32| {
        let k = k.clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        (a.0.lerp(b.0, k), a.1.lerp(b.1, k))
    };
    if p.cheer > 0.0 && p.swing_t > 0.6 {
        let w = (t * 10.0).sin() * 0.08;
        return (vec3(0.34 + w, 0.46, 0.1), vec3(0.42 + w * 2.0, 0.82, 0.1));
    }
    if p.swing_t < 0.16 {
        return mix(contact, follow, p.swing_t / 0.16);
    }
    if p.swing_t < 0.6 {
        return mix(follow, idle, (p.swing_t - 0.16) / 0.44);
    }
    match p.prep_t {
        x if x < 0.0 => idle,
        x if x < 0.10 => mix(back, contact, 1.0 - x / 0.10),
        x if x < 0.75 => mix(idle, back, (0.75 - x) / 0.4),
        _ => idle,
    }
}
