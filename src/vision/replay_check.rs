//! Análise offline de uma gravação (.prec): roda pose, mão e rastreamento de cor quadro
//! a quadro, sem tela, e mede quanto cada marca oscila. Uso:
//! `PREC=arquivo.prec cargo test --release analisa_gravacao -- --ignored --nocapture`

use super::hand::{roi_from_body, roi_from_hand, HandNet, PalmNet, Roi};
use super::pose::PoseNet;
use super::racket::{ColorModel, RacketTracker};
use super::*;

#[test]
#[ignore]
fn analisa_gravacao() {
    let path = std::env::var("PREC").expect("PREC=arquivo.prec");
    let right = std::env::var("CANHOTO").is_err();
    let frames = record::load(std::path::Path::new(&path)).unwrap();
    let mut pose = PoseNet::new().unwrap();
    let mut hand = HandNet::new().unwrap();
    let mut palm = PalmNet::new().unwrap();
    let mut tracker = RacketTracker::default();
    let mut cal = Calib { right_handed: right, hand: std::env::var("ANTES").is_err(), ..Default::default() };
    let mut hint: Option<racket::HandHint> = None;
    let mut last_hand: Option<hand::HandObs> = None;
    let mut body: Option<Body> = None;
    let mut rows = vec![];
    let mut reach = super::reach::Reach::default();
    let mut reach_rows = String::new();
    for (i, (t, jpg)) in frames.iter().enumerate() {
        let Some(mut v) = camera::shrink_many(nokhwa::utils::FrameFormat::MJPEG, jpg, 0, 0, *t, &[240, 480]) else { continue };
        let hi = v.pop().unwrap();
        let f = v.pop().unwrap();
        if i % 2 == 0 {
            if let Some(b) = pose.infer(&f).unwrap() {
                body = Some(b);
            }
        }
        // Calibração como no jogo: pele aprendida no rosto.
        if cal.color.is_none() {
            if let Some(b) = body.filter(|b| b.ok(NOSE)) {
                let s = b.scale();
                cal.center_x = b.shoulders().x;
                cal.scale = s;
                cal.color = ColorModel::learn_skin(&f, b.j[NOSE].p + vec2(0.0, s * 0.12), (s * 0.10).max(0.015)).ok();
                println!("pele aprendida no quadro {i}: {:?}", cal.color.map(|m| m.coverage(&f)));
            }
        }
        let h = hi.h as f32;
        let roi = last_hand.map(|l| roi_from_hand(&l, h)).or_else(|| body.and_then(|b| roi_from_body(&b, right, h)));
        let mut found = roi.map(|r| hand.infer(&hi, r, *t).unwrap()).filter(|o| o.score > 0.5);
        if found.is_none() {
            if let Some(r) = body.and_then(|b| roi_from_body(&b, right, h)) {
                if let Some((r2, _)) = palm.find(&hi, Roi { c: r.c, size: r.size * 2.2, up: vec2(0.0, -1.0) }).unwrap() {
                    found = Some(hand.infer(&hi, r2, *t).unwrap()).filter(|o| o.score > 0.5);
                }
            }
        }
        if std::env::var("ANTES").is_err() {
            if let (Some(o), Some(b)) = (found, body) {
                let w = if right { R_WRIST } else { L_WRIST };
                if b.ok(w) && o.pts[0].truncate().distance(b.j[w].p) > b.scale() * 0.7 {
                    found = None;
                }
            }
        }
        last_hand = found;
        if let Some(o) = found {
            hint = Some(racket::HandHint { palm: o.palm(), t: o.t });
        }
        if let Some(b) = body.filter(|b| b.t > reach.t) {
            let cue = found.map(|o| super::reach::HandCue { wrist: o.pts[0].truncate(), size: o.size() });
            if let Some(m) = reach.update(&b, right, cue, 0.07) {
                // Como era: só o tamanho da mão, no eixo da câmera.
                let old = found.map_or(f32::NAN, |o| {
                    super::paddle::distance(0.5, b.scale()) - super::paddle::distance(hand::HAND_SIZE, o.size())
                });
                reach_rows += &format!("{:.4} {:.4} {:.4} {:.4} {:.3} {:.3}\n", b.t, m.reach, reach.reach, old, m.yaw, m.trust);
            }
        }
        let r = tracker.update(&f, body.as_ref(), &cal, hint);
        rows.push((*t, found.map(|o| (o.palm(), o.score)), r.map(|r| (r.p, r.by_color)), body.map(|b| b.scale())));
    }
    // Estatística: oscilação quadro a quadro (cm) e distância da marca de cor à palma.
    let cm = |d: f32, s: f32| d / s * 50.0;
    let (mut jh, mut jr, mut gap, mut n, mut nh, mut nr, mut far) = (0.0, 0.0, 0.0, 0, 0, 0, 0);
    for w in rows.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let s = b.3.unwrap_or(0.25);
        if let (Some(ha), Some(hb)) = (a.1, b.1) {
            jh += cm(ha.0.distance(hb.0), s);
            nh += 1;
        }
        if let (Some(ra), Some(rb)) = (a.2, b.2) {
            jr += cm(ra.0.distance(rb.0), s);
            nr += 1;
        }
        if let (Some(hb), Some(rb)) = (b.1, b.2) {
            let d = cm(hb.0.distance(rb.0), s);
            gap += d;
            far += (d > 12.0) as u32;
            n += 1;
        }
    }
    let with_hand = rows.iter().filter(|r| r.1.is_some()).count();
    let by_color = rows.iter().filter(|r| r.2.is_some_and(|x| x.1)).count();
    println!("quadros: {}, mão 3D vista em {with_hand}, marca pela cor em {by_color}", rows.len());
    println!("movimento médio por quadro: palma (mão 3D) {:.1} cm, marca da raquete {:.1} cm", jh / nh.max(1) as f32, jr / nr.max(1) as f32);
    println!("distância média marca→palma: {:.1} cm; quadros com a marca a mais de 12 cm da palma: {far} de {n}", gap / n.max(1) as f32);
    // Para desenhar: posições por quadro.
    let mut out = String::new();
    for r in &rows {
        let p = r.1.map_or((f32::NAN, f32::NAN), |h| (h.0.x, h.0.y));
        let q = r.2.map_or((f32::NAN, f32::NAN), |h| (h.0.x, h.0.y));
        out += &format!("{:.4} {} {} {} {} {}\n", r.0, p.0, p.1, q.0, q.1, r.2.is_some_and(|x| x.1) as u8);
    }
    std::fs::write("/tmp/rec/track.txt", out).unwrap();
    std::fs::write("/tmp/rec/reach.txt", reach_rows).unwrap();
}
