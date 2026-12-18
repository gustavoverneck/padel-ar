//! Segue a raquete pela cor da borracha, em toda imagem da câmera.
//!
//! A cor é comparada em cromaticidade (r,g normalizados), então sombra e brilho
//! mudam pouco o resultado. Custa uma passada na imagem de 320x240.

use super::{Body, Calib, Frame, RacketObs, L_ELBOW, L_WRIST, NOSE, R_ELBOW, R_WRIST};
use macroquad::math::{vec2, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct ColorModel {
    /// Direção da cor a partir do cinza, no plano (r, g).
    pub d: Vec2,
    len2: f32,
    /// Tolerância de matiz (desvio perpendicular ao quadrado).
    tol2: f32,
    /// Modelo de pele: a "raquete" é a mão.
    pub skin: bool,
}

fn chroma(p: &[u8]) -> Option<Vec2> {
    let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
    let s = r + g + b;
    // Escuro demais: a cor é só ruído.
    (s > 70.0).then(|| vec2(r / s - 1.0 / 3.0, g / s - 1.0 / 3.0))
}

impl ColorModel {
    /// Aprende a cor no círculo de calibração. `Err` explica o que corrigir.
    pub fn learn(f: &Frame, center: Vec2, radius: f32) -> Result<ColorModel, &'static str> {
        let (cx, cy, r) = (center.x * f.h as f32, center.y * f.h as f32, radius * f.h as f32);
        let mut v: Vec<Vec2> = Vec::new();
        for y in (cy - r).max(0.0) as usize..((cy + r) as usize).min(f.h) {
            for x in (cx - r).max(0.0) as usize..((cx + r) as usize).min(f.w) {
                if vec2(x as f32 - cx, y as f32 - cy).length() < r {
                    if let Some(c) = chroma(&f.rgb[(y * f.w + x) * 3..]) {
                        v.push(c);
                    }
                }
            }
        }
        if v.len() < 20 {
            return Err("Muito escuro: use o lado colorido e acenda uma luz");
        }
        let med = |k: fn(&Vec2) -> f32| {
            let mut a: Vec<f32> = v.iter().map(k).collect();
            a.sort_by(f32::total_cmp);
            a[a.len() / 2]
        };
        let d = vec2(med(|c| c.x), med(|c| c.y));
        if d.length() < 0.13 {
            return Err("Mostre o lado colorido da raquete no círculo");
        }
        let m = ColorModel { d, len2: d.length_squared(), tol2: 0.0036, skin: false };
        let inside = v.iter().filter(|c| m.matches_c(**c)).count();
        if inside * 10 < v.len() * 6 {
            return Err("Encha o círculo com a raquete");
        }
        Ok(m)
    }

    /// Aprende a cor da pele no rosto. A pele tem pouca cor, então a tolerância
    /// acompanha: mais apertada que a da raquete.
    pub fn learn_skin(f: &Frame, center: Vec2, radius: f32) -> Result<ColorModel, &'static str> {
        let (cx, cy, r) = (center.x * f.h as f32, center.y * f.h as f32, radius * f.h as f32);
        let mut v: Vec<Vec2> = Vec::new();
        for y in (cy - r).max(0.0) as usize..((cy + r) as usize).min(f.h) {
            for x in (cx - r).max(0.0) as usize..((cx + r) as usize).min(f.w) {
                if vec2(x as f32 - cx, y as f32 - cy).length() < r {
                    if let Some(c) = chroma(&f.rgb[(y * f.w + x) * 3..]) {
                        v.push(c);
                    }
                }
            }
        }
        if v.len() < 20 {
            return Err("Muito escuro: acenda uma luz em você");
        }
        let med = |k: fn(&Vec2) -> f32| {
            let mut a: Vec<f32> = v.iter().map(k).collect();
            a.sort_by(f32::total_cmp);
            a[a.len() / 2]
        };
        let d = vec2(med(|c| c.x), med(|c| c.y));
        if d.length() < 0.03 {
            return Err("A luz está muito branca ou fraca para ver a pele");
        }
        let tol = (d.length() * 0.32).clamp(0.02, 0.045);
        Ok(ColorModel { d, len2: d.length_squared(), tol2: tol * tol, skin: true })
    }

    #[inline]
    fn matches_c(&self, c: Vec2) -> bool {
        let proj = c.dot(self.d) / self.len2;
        // Perpendicular pequeno = mesmo matiz. Limite 0.55 tolera borrão de
        // movimento e ainda separa borracha vermelha de pele (~0.3).
        (0.55..1.9).contains(&proj) && (c - self.d * proj).length_squared() < self.tol2
    }

    /// Quanto da cor da raquete há no pixel: 0 = nada, 1 = igual. Matiz errado = 0.
    #[inline]
    fn amount(&self, p: &[u8]) -> f32 {
        let Some(c) = chroma(p) else { return 0.0 };
        let proj = c.dot(self.d) / self.len2;
        if (c - self.d * proj).length_squared() < self.tol2 { proj } else { 0.0 }
    }

    /// Fração da imagem que tem a cor da raquete (avisa sobre roupa/parede iguais).
    pub fn coverage(&self, f: &Frame) -> f32 {
        let n = f.rgb.chunks_exact(3).filter(|p| chroma(p).is_some_and(|c| self.matches_c(c))).count();
        n as f32 / (f.w * f.h) as f32
    }
}

/// Forma da mancha da raquete: covariância (xx, yy, xy) em alturas de imagem².
/// Uma face redonda inclinada aparece como elipse; o achatamento dá o ângulo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub cov: [f32; 3],
}

impl Shape {
    /// (diâmetro maior, diâmetro menor, direção do eixo maior).
    pub fn axes(&self) -> (f32, f32, Vec2) {
        let [a, d, b] = self.cov;
        let (tr, det) = (a + d, a * d - b * b);
        let disc = (tr * tr * 0.25 - det).max(0.0).sqrt();
        let (l1, l2) = (tr * 0.5 + disc, (tr * 0.5 - disc).max(0.0));
        let axis = if b.abs() > 1e-12 { vec2(b, l1 - a) } else if a >= d { Vec2::X } else { Vec2::Y };
        // Disco cheio de raio R tem variância R²/4 em qualquer eixo.
        (4.0 * l1.sqrt(), 4.0 * l2.sqrt(), axis.normalize_or(Vec2::X))
    }
    /// Largura da mancha ao longo de `u` (unitário).
    pub fn width(&self, u: Vec2) -> f32 {
        let [a, d, b] = self.cov;
        4.0 * (a * u.x * u.x + d * u.y * u.y + 2.0 * b * u.x * u.y).max(0.0).sqrt()
    }
}

/// Palma vista pela IA da mão, para guiar a marca no modo mão.
#[derive(Clone, Copy, Debug)]
pub struct HandHint {
    pub palm: Vec2,
    pub t: f64,
}

const CELL: usize = 8;
/// Nenhum braço passa disto, em troncos por segundo (~20 m/s).
pub const MAX_SPEED: f32 = 40.0;

#[derive(Default)]
pub struct RacketTracker {
    last: Option<RacketObs>,
    cells: Vec<u16>,
    mask: Vec<bool>,
    prev: Vec<u8>,
    shape: Option<Shape>,
    avoid: Vec<(Vec2, f32)>,
    /// Modo mão: última palma usada, velocidade dela e o filtro da marca.
    palm: Option<(f64, Vec2)>,
    palm_v: Vec2,
    euro: super::OneEuro,
}

impl RacketTracker {
    pub fn update(&mut self, f: &Frame, body: Option<&Body>, cal: &Calib, hint: Option<HandHint>) -> Option<RacketObs> {
        // Modo mão: a IA da mão manda. A palma, levada para este quadro pela velocidade,
        // é a marca; a cor da pele só entra quando a mão some, e só perto dela.
        if cal.hand {
            if let Some(h) = hint.filter(|h| f.t >= h.t && f.t - h.t < 0.15) {
                if self.palm.is_none_or(|q| q.0 != h.t) {
                    let v = self.palm.filter(|q| h.t - q.0 > 0.001 && h.t - q.0 < 0.2).map(|q| (h.palm - q.1) / (h.t - q.0) as f32);
                    self.palm_v = v.map_or(Vec2::ZERO, |v| (self.palm_v + v) * 0.5).clamp_length_max(8.0);
                    self.palm = Some((h.t, h.palm));
                }
                // A IA da mão roda a ~20 Hz; entre uma e outra, a palma anda pela velocidade.
                let p = self.euro.update(f.t, h.palm + self.palm_v * (f.t - h.t).min(0.1) as f32);
                self.last = Some(RacketObs { p, v: self.palm_v, t: f.t, by_color: true, shape: None });
                self.prev.clone_from(&f.rgb);
                return self.last;
            }
        }
        self.euro.reset();
        let hint_palm = hint.filter(|h| cal.hand && f.t - h.t < 0.5).map(|h| h.palm);
        let hand = cal.color.is_some_and(|m| m.skin);
        let wrist = body.and_then(|b| {
            let w = if cal.right_handed { R_WRIST } else { L_WRIST };
            let age = (f.t - b.t).clamp(0.0, 0.10) as f32;
            let tip = if hand { palm(b, cal.right_handed)? } else { forearm_tip(b, cal.right_handed)? };
            Some(tip + b.j[w].v * age * 0.8)
        });
        let wrist = hint_palm.or(wrist);
        if hand && wrist.is_none() {
            return None; // sem pista de onde está a mão, não procura a pele na imagem toda
        }
        let scale = body.map_or(cal.scale, |b| b.scale());
        // Com a mão, o rosto e a outra mão têm a mesma cor: ficam de fora da busca.
        self.avoid.clear();
        if let (true, Some(b)) = (hand, body) {
            if b.ok(NOSE) {
                self.avoid.push((b.j[NOSE].p + vec2(0.0, scale * 0.15), scale * 0.75));
            }
            let other = if cal.right_handed { L_WRIST } else { R_WRIST };
            if b.ok(other) {
                self.avoid.push((b.j[other].p, scale * 0.45));
            }
        }
        self.shape = None;
        let found = cal.color.and_then(|m| {
            let sharp = self.blob(f, &m, wrist, scale, false);
            // Um salto impossível é outro objeto da mesma cor: o borrão tem prioridade.
            let near = |p: &Vec2| {
                self.last.filter(|l| l.by_color && f.t - l.t < 0.2).is_none_or(|l| p.distance(l.p) < scale * MAX_SPEED * (f.t - l.t) as f32)
            };
            if sharp.as_ref().is_some_and(near) {
                return sharp;
            }
            self.blob(f, &m, wrist, scale, true).or(sharp)
        });
        self.prev.clone_from(&f.rgb);
        let (p, by_color) = match (found, wrist) {
            (Some(p), _) => (p, true),
            (None, Some(w)) => {
                // Um ou dois quadros sem cor: confia na inércia, não pula pro pulso.
                if let Some(l) = self.last.filter(|l| l.by_color && f.t - l.t < 0.13) {
                    return Some(l);
                }
                (w, false)
            }
            _ => {
                self.last = self.last.filter(|l| f.t - l.t < 0.15);
                return self.last;
            }
        };
        let v = match self.last {
            // Velocidade só entre medidas da mesma origem; trocar de origem não é golpe.
            Some(l) if l.by_color == by_color && f.t > l.t => {
                if !by_color && p == l.p {
                    return Some(l); // pose ainda não trouxe dado novo
                }
                let raw = (p - l.p) / (f.t - l.t) as f32;
                if raw.length() > scale * MAX_SPEED { Vec2::ZERO } else { l.v.lerp(raw, 0.75) }
            }
            _ => Vec2::ZERO,
        };
        let shape = if by_color { self.shape } else { None };
        self.last = Some(RacketObs { p, v, t: f.t, by_color, shape });
        self.last
    }

    /// `blur`: segunda chance para golpe rápido. O borrão dilui a cor no fundo, então
    /// aceita cor fraca, mas só onde ela ACABOU de aparecer. Pele e objetos parados
    /// da mesma cor ficam de fora.
    fn blob(&mut self, f: &Frame, m: &ColorModel, wrist: Option<Vec2>, scale: f32, blur: bool) -> Option<Vec2> {
        if blur && (self.prev.len() != f.rgb.len() || (wrist.is_none() && self.last.is_none())) {
            return None;
        }
        let (cw, ch) = (f.w.div_ceil(CELL), f.h.div_ceil(CELL));
        self.cells.clear();
        self.cells.resize(cw * ch, 0);
        self.mask.clear();
        self.mask.resize(f.w * f.h, false);
        for y in 0..f.h {
            let row = &f.rgb[y * f.w * 3..(y + 1) * f.w * 3];
            for (x, px) in row.chunks_exact(3).enumerate() {
                // Descarta cinza com inteiros antes de fazer contas em ponto flutuante.
                let mx = px[0].max(px[1]).max(px[2]);
                let mn = px[0].min(px[1]).min(px[2]);
                if mx - mn < if blur { 12 } else { 18 } {
                    continue;
                }
                let hit = if blur {
                    let a = m.amount(px);
                    a > 0.20 && a - m.amount(&self.prev[(y * f.w + x) * 3..]) > 0.14
                } else {
                    chroma(px).is_some_and(|c| m.matches_c(c))
                };
                if hit {
                    self.cells[(y / CELL) * cw + x / CELL] += 1;
                    self.mask[y * f.w + x] = true;
                }
            }
        }
        // Onde esperamos a raquete: previsão pela velocidade, senão perto da mão.
        let pred = self
            .last
            .filter(|l| l.by_color && f.t - l.t < 0.25)
            // Preso num objeto longe da mão? Esquece a previsão e volta para a mão.
            .filter(|l| wrist.is_none_or(|w| w.distance(l.p) < scale * 2.6))
            .map(|l| l.p + l.v * (f.t - l.t) as f32);
        // Borrão é largo: a janela de busca acompanha.
        let wide = if blur { 2.0 } else { 1.0 };
        let h = f.h as f32;
        let mut best = (0.0f32, Vec2::ZERO);
        for cy in 0..ch {
            for cx in 0..cw {
                if self.cells[cy * cw + cx] < 10 {
                    continue;
                }
                let mut n = 0u32;
                for yy in cy.saturating_sub(1)..(cy + 2).min(ch) {
                    for xx in cx.saturating_sub(1)..(cx + 2).min(cw) {
                        n += self.cells[yy * cw + xx] as u32;
                    }
                }
                let c = vec2((cx as f32 + 0.5) * CELL as f32, (cy as f32 + 0.5) * CELL as f32) / h;
                if self.avoid.iter().any(|(q, r)| c.distance(*q) < *r) {
                    continue;
                }
                let near = |q: Vec2, r: f32| (-(c - q).length_squared() / (r * r)).exp();
                let mut s = n as f32;
                if let Some(q) = pred {
                    s *= 0.15 + near(q, scale * wide);
                }
                if let Some(q) = wrist {
                    // Com a pele, só perto da mão: porta de madeira e rosto têm a mesma cor.
                    if c.distance(q) > scale * if m.skin { 0.9 } else { 2.6 } {
                        continue; // ninguém tem braço desse tamanho
                    }
                    s *= 0.02 + near(q, scale * 1.6 * wide);
                }
                if s > best.0 {
                    best = (s, c);
                }
            }
        }
        if best.0 <= 0.0 {
            return None;
        }
        // Centroide fino: três passos de mean-shift na máscara.
        // A mão é menor que a raquete, e o antebraço da mesma cor puxaria o centro.
        let size = if m.skin { 0.22 } else { 0.35 };
        let r = (scale * size * wide).clamp(0.03, 0.22) * h;
        let mut c = best.1 * h;
        let mut count = 0u32;
        let mut mom = [0f64; 3];
        for _ in 0..3 {
            let (mut sx, mut sy) = (0u64, 0u64);
            count = 0;
            mom = [0.0; 3];
            for y in (c.y - r).max(0.0) as usize..((c.y + r) as usize + 1).min(f.h) {
                for x in (c.x - r).max(0.0) as usize..((c.x + r) as usize + 1).min(f.w) {
                    if self.mask[y * f.w + x] {
                        sx += x as u64;
                        let (dx, dy) = (x as f64 - c.x as f64, y as f64 - c.y as f64);
                        mom[0] += dx * dx;
                        mom[1] += dy * dy;
                        mom[2] += dx * dy;
                        sy += y as u64;
                        count += 1;
                    }
                }
            }
            if count == 0 {
                return None;
            }
            let nc = vec2(sx as f32, sy as f32) / count as f32;
            let (ex, ey, n) = ((nc.x - c.x) as f64, (nc.y - c.y) as f64, count as f64);
            mom[0] -= n * ex * ex;
            mom[1] -= n * ey * ey;
            mom[2] -= n * ex * ey;
            c = nc;
        }
        // "Chegou" longe de onde estava, mas já existia ali no quadro anterior?
        // Então é um objeto parado da mesma cor, não a raquete.
        let far = self.last.is_some_and(|l| l.by_color && f.t - l.t < 0.2 && l.p.distance(c / h) > scale * 0.7);
        if far && !blur && self.prev.len() == f.rgb.len() {
            let mut still = 0;
            for y in (c.y - r).max(0.0) as usize..((c.y + r) as usize + 1).min(f.h) {
                for x in (c.x - r).max(0.0) as usize..((c.x + r) as usize + 1).min(f.w) {
                    let i = y * f.w + x;
                    still += (self.mask[i] && m.amount(&self.prev[i * 3..]) > 0.5) as u32;
                }
            }
            if still * 10 > count * 6 {
                return None;
            }
        }
        let ok = count >= if blur { 24 } else { 14 };
        if ok {
            // Forma com borda suave: pixels da borda, meio raquete e meio fundo, contam
            // pela fração de cor. É o que dá precisão abaixo de um pixel ao tamanho.
            let (mut sw, mut m1, mut m2) = (0f64, [0f64; 2], [0f64; 3]);
            let r2 = r * 1.15;
            for y in (c.y - r2).max(0.0) as usize..((c.y + r2) as usize + 1).min(f.h) {
                for x in (c.x - r2).max(0.0) as usize..((c.x + r2) as usize + 1).min(f.w) {
                    // Só a borda colada à raquete, e com boa parte da cor: a pele da mão
                    // e do rosto tem um pouco de vermelho e não pode entrar.
                    let i = y * f.w + x;
                    let touch = self.mask[i]
                        || (x > 0 && self.mask[i - 1])
                        || (x + 1 < f.w && self.mask[i + 1])
                        || (y > 0 && self.mask[i - f.w])
                        || (y + 1 < f.h && self.mask[i + f.w]);
                    if !touch {
                        continue;
                    }
                    let a = m.amount(&f.rgb[i * 3..]);
                    let wgt = if self.mask[i] { 1.0 } else { ((a - 0.4) / 0.5).clamp(0.0, 1.0) as f64 };
                    if wgt > 0.0 {
                        let (dx, dy) = (x as f64 - c.x as f64, y as f64 - c.y as f64);
                        sw += wgt;
                        m1[0] += wgt * dx;
                        m1[1] += wgt * dy;
                        m2[0] += wgt * dx * dx;
                        m2[1] += wgt * dy * dy;
                        m2[2] += wgt * dx * dy;
                    }
                }
            }
            if sw > 8.0 {
                let (ex, ey) = (m1[0] / sw, m1[1] / sw);
                let k = 1.0 / ((h as f64) * (h as f64));
                let cov = [(m2[0] / sw - ex * ex) * k, (m2[1] / sw - ey * ey) * k, (m2[2] / sw - ex * ey) * k];
                self.shape = Some(Shape { cov: cov.map(|v| v as f32) });
            } else {
                let k = 1.0 / (count as f64 * (h as f64) * (h as f64));
                self.shape = Some(Shape { cov: [(mom[0] * k) as f32, (mom[1] * k) as f32, (mom[2] * k) as f32] });
            }
        }
        ok.then_some(c / h)
    }
}

/// Meio da palma: um pouco além do punho, na direção do antebraço.
pub fn palm(b: &Body, right: bool) -> Option<Vec2> {
    let (e, w) = if right { (R_ELBOW, R_WRIST) } else { (L_ELBOW, L_WRIST) };
    if !b.ok(w) {
        return None;
    }
    let wp = b.j[w].p;
    Some(if b.ok(e) { wp + (wp - b.j[e].p).clamp_length_max(b.scale()) * 0.25 } else { wp })
}

/// Estimativa da raquete só pelo braço: prolonga o antebraço.
pub fn forearm_tip(b: &Body, right: bool) -> Option<Vec2> {
    let (e, w) = if right { (R_ELBOW, R_WRIST) } else { (L_ELBOW, L_WRIST) };
    if !b.ok(w) {
        return None;
    }
    let wp = b.j[w].p;
    Some(if b.ok(e) { wp + (wp - b.j[e].p).clamp_length_max(b.scale()) * 0.5 } else { wp })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn scene(p: Vec2, t: f64) -> Frame {
        let (w, h) = (320, 240);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let q = vec2(x as f32, y as f32) / h as f32;
                let n = ((x * 7 + y * 13) % 17) as u8;
                let c = if q.distance(p) < 0.05 {
                    [185, 35, 40] // borracha
                } else if q.distance(vec2(0.66, 0.3)) < 0.09 {
                    [205, 150, 125] // rosto
                } else {
                    [120, 118, 110]
                };
                for k in 0..3 {
                    rgb[(y * w + x) * 3 + k] = c[k] + n;
                }
            }
        }
        Frame { w, h, rgb, t }
    }

    #[test]
    fn aprende_e_segue_a_raquete() {
        let m = ColorModel::learn(&scene(vec2(0.9, 0.5), 0.0), vec2(0.9, 0.5), 0.045).unwrap();
        let cal = Calib { color: Some(m), ..Default::default() };
        let mut tr = RacketTracker::default();
        for i in 0..60 {
            let t = i as f64 / 60.0;
            let p = vec2(0.3 + 0.7 * t as f32, 0.5 + 0.2 * (t as f32 * 5.0).sin());
            let o = tr.update(&scene(p, t), None, &cal, None).unwrap();
            assert!(o.p.distance(p) < 0.01, "quadro {i}: {:?} x {p:?}", o.p);
            if i > 5 {
                assert!((o.v.x - 0.7).abs() < 0.25, "vel {:?}", o.v);
            }
        }
    }

    use super::super::{Joint, L_SHOULDER, R_SHOULDER};

    /// Pessoa com rosto, as duas mãos e parede bege: segue a mão certa.
    #[test]
    fn segue_a_mao_e_nao_o_rosto() {
        let skin = [208u8, 152, 126];
        let (w, h) = (320usize, 240usize);
        let frame = |hand: Vec2, t: f64| {
            let mut rgb = vec![0u8; w * h * 3];
            for y in 0..h {
                for x in 0..w {
                    let q = vec2(x as f32, y as f32) / h as f32;
                    let n = ((x * 7 + y * 13) % 11) as u8;
                    let c = if q.distance(vec2(0.66, 0.30)) < 0.07 || q.distance(hand) < 0.03 || q.distance(vec2(0.45, 0.62)) < 0.03 {
                        skin
                    } else if (q.x - 0.66).abs() < 0.11 && (0.38..0.75).contains(&q.y) {
                        [60, 80, 120] // camisa
                    } else if q.x < 0.25 {
                        [196, 178, 150] // parede bege
                    } else {
                        [120, 118, 112]
                    };
                    for k in 0..3 {
                        rgb[(y * w + x) * 3 + k] = c[k].saturating_add(n);
                    }
                }
            }
            Frame { w, h, rgb, t }
        };
        let body = |hand: Vec2, t: f64| {
            let mut j = [Joint::default(); 17];
            let mut set = |i: usize, p: Vec2| j[i] = Joint { p, conf: 0.9, ..Default::default() };
            set(NOSE, vec2(0.66, 0.30));
            set(L_SHOULDER, vec2(0.57, 0.42));
            set(R_SHOULDER, vec2(0.75, 0.42));
            set(R_ELBOW, hand.lerp(vec2(0.75, 0.42), 0.5) + vec2(0.03, 0.02));
            set(R_WRIST, hand - (hand - vec2(0.75, 0.42)).normalize() * 0.03);
            set(L_WRIST, vec2(0.45, 0.60));
            set(L_ELBOW, vec2(0.50, 0.52));
            super::super::Body { j, t }
        };
        let f0 = frame(vec2(0.92, 0.5), 0.0);
        let m = ColorModel::learn_skin(&f0, vec2(0.66, 0.30), 0.03).unwrap();
        assert!(m.coverage(&f0) < 0.05, "parede bege confundida com pele: {}", m.coverage(&f0));
        let cal = Calib { color: Some(m), ..Default::default() };
        let mut tr = RacketTracker::default();
        for i in 0..40 {
            let t = i as f64 / 30.0;
            let hand = vec2(0.80 + 0.2 * (t as f32 * 3.0).sin().abs(), 0.35 + 0.25 * (t as f32 * 2.0).cos().abs());
            let o = tr.update(&frame(hand, t), Some(&body(hand, t)), &cal, None).unwrap();
            assert!(o.by_color && o.p.distance(hand) < 0.02, "quadro {i}: {:?} x {hand:?}", o.p);
        }
    }

    /// Câmera real suaviza a borda. Com contorno suave, o diâmetro sai com erro bem
    /// menor que um pixel, mesmo com a raquete pequena na imagem.
    #[test]
    fn tamanho_abaixo_do_pixel() {
        let (w, h) = (320usize, 240usize);
        let disc = |c: Vec2, rad: f32| {
            let mut rgb = vec![0u8; w * h * 3];
            for y in 0..h {
                for x in 0..w {
                    let mut cov = 0.0;
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let q = vec2(x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0);
                            cov += (q.distance(c) < rad) as u8 as f32 / 16.0;
                        }
                    }
                    let n = ((x * 7 + y * 13) % 9) as f32 - 4.0;
                    for k in 0..3 {
                        let v = [185.0, 35.0, 40.0][k] * cov + 120.0 * (1.0 - cov) + n;
                        rgb[(y * w + x) * 3 + k] = v.clamp(0.0, 255.0) as u8;
                    }
                }
            }
            Frame { w, h, rgb, t: 0.0 }
        };
        let m = ColorModel::learn(&disc(vec2(200.0, 120.0), 12.0), vec2(200.0, 120.0) / 240.0, 0.03).unwrap();
        let cal = Calib { color: Some(m), ..Default::default() };
        let mut worst = 0.0f32;
        for i in 0..20 {
            let rad = 8.0 + i as f32 * 0.1;
            let c = vec2(200.3 + i as f32 * 0.37, 120.6);
            let mut tr = RacketTracker::default();
            let mut f = disc(c, rad);
            f.t = i as f64;
            let o = tr.update(&f, None, &cal, None).unwrap();
            let d = o.shape.unwrap().axes().0 * 240.0;
            worst = worst.max((d / (2.0 * rad) - 1.0).abs());
        }
        println!("pior erro do diâmetro com raquete de 16-20 px: {:.1}%", worst * 100.0);
        assert!(worst < 0.03);
    }

    #[test]
    fn recusa_cor_neutra_e_pele() {
        let f = scene(vec2(0.9, 0.5), 0.0);
        assert!(ColorModel::learn(&f, vec2(0.2, 0.8), 0.045).is_err());
        assert!(ColorModel::learn(&f, vec2(0.66, 0.3), 0.045).is_err());
    }
}
