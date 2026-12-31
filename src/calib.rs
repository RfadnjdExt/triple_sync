use crate::config::Config;
use crate::dsp::{self, RATE};
use crate::win::{self, Enumerator};
use std::thread::sleep;
use std::time::{Duration, Instant};

const FLAGS: u32 = 0x8000_0000 | 0x0800_0000;
const PAD: i64 = 1440;
const SHOTS: usize = 3;
const FIRST_MS: u128 = 1500;
const GAP_MS: u128 = 2200;

fn time_of(marks: &[(usize, i64)], k: usize) -> i64 {
    let mut m = marks[0];
    for x in marks {
        if x.0 <= k {
            m = *x;
        } else {
            break;
        }
    }
    m.1 + ((k - m.0) as i64) * 10_000_000 / RATE as i64
}

fn hush(n: usize) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let v = if i % 2 == 0 { 0.001 } else { -0.001 };
            [v, v]
        })
        .collect()
}

pub fn measure(out_id: &str) -> Result<i64, String> {
    measure_at(out_id, 1.0)
}

fn measure_loud(out_id: &str, log: &mut dyn FnMut(&str)) -> Result<i64, String> {
    let mut r = measure_at(out_id, 1.0);
    for g in [2.0f32, 3.2] {
        if !matches!(&r, Err(e) if e.starts_with("bunyi tes") || e.starts_with("hasil tidak")) {
            break;
        }
        log("  kurang jelas, volume bunyi tes dinaikkan...");
        r = measure_at(out_id, g);
    }
    r
}

fn measure_at(out_id: &str, gain: f32) -> Result<i64, String> {
    let en = Enumerator::new()?;
    let mic = en.default_device(1)?.client()?;
    let mf = win::float_format(1, RATE);
    mic.initialize(FLAGS, 2_000_000, &mf)?;
    let cc = mic.capture_service()?;
    let cl = en.get(out_id)?.client()?;
    let of = win::float_format(2, RATE);
    cl.initialize(FLAGS, 2_000_000, &of)?;
    let rc = cl.render_service()?;
    rc.write(&hush(PAD as usize))?;
    mic.start()?;
    cl.start()?;
    let tpl = dsp::chirp();
    let click: Vec<[f32; 2]> = tpl.iter().map(|&s| [s * gain, s * gain]).collect();
    let mut rec: Vec<f32> = Vec::new();
    let mut marks: Vec<(usize, i64)> = Vec::new();
    let mut shots: Vec<(i64, i64)> = Vec::new();
    let t0 = Instant::now();
    let total = Duration::from_millis((FIRST_MS + GAP_MS * SHOTS as u128 + 300) as u64);
    let run = (|| -> Result<(), String> {
        while t0.elapsed() < total {
            while let Some(p) = cc.read(4)? {
                let q = if p.qpc > 0 { p.qpc } else { win::qpc_100ns() };
                marks.push((rec.len(), q));
                if p.silent {
                    rec.extend(std::iter::repeat(0.0f32).take(p.frames as usize));
                } else {
                    for c in p.data.chunks_exact(4) {
                        rec.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
                    }
                }
            }
            let pad = cl.padding()? as i64;
            let due = FIRST_MS + GAP_MS * shots.len() as u128;
            if shots.len() < SHOTS && t0.elapsed().as_millis() >= due {
                let tw = win::qpc_100ns();
                rc.write(&click)?;
                shots.push((tw, pad));
            } else if pad < PAD {
                rc.write(&hush((PAD - pad) as usize))?;
            }
            sleep(Duration::from_millis(3));
        }
        Ok(())
    })();
    let _ = cl.stop();
    let _ = mic.stop();
    run?;
    if marks.is_empty() {
        return Err(String::from("mikrofon tidak memberi data"));
    }
    let first = marks[0].1;
    let idx = |t: i64| -> usize { (((t - first).max(0) as i128) * RATE as i128 / 10_000_000) as usize };
    let mut res: Vec<i64> = Vec::new();
    for (tw, pad) in shots {
        let a = idx(tw);
        let b = idx(tw + 21_000_000).min(rec.len());
        if b <= a + tpl.len() {
            continue;
        }
        if let Some(k) = dsp::locate(&rec[a..b], &tpl) {
            let td = time_of(&marks, a + k);
            let l = (td - tw) - pad * 10_000_000 / RATE as i64;
            let us = l / 10;
            if us > -100_000 && us < 2_000_000 {
                res.push(us);
            }
        }
    }
    if res.len() < 2 {
        return Err(String::from(
            "bunyi tes tidak terdeteksi; naikkan volume, dekatkan perangkat ke mikrofon laptop, cek izin mikrofon",
        ));
    }
    res.sort();
    let spread = res[res.len() - 1] - res[0];
    if spread > 40_000 {
        return Err(format!("hasil tidak konsisten (selisih {:.1} ms), ulangi", spread as f64 / 1000.0));
    }
    Ok(res[res.len() / 2])
}

// Filter 300 Hz - 4 kHz: rentang yang cukup akurat di mikrofon laptop.
#[derive(Default)]
struct Band {
    low: f32,
    high: f32,
}

impl Band {
    fn step(&mut self, x: f32) -> f32 {
        let a = |f: f32| 1.0 - (-std::f32::consts::TAU * f / RATE as f32).exp();
        self.low += a(300.0) * (x - self.low);
        self.high += a(4000.0) * ((x - self.low) - self.high);
        self.high
    }
}

fn db(x: &[f32]) -> f32 {
    10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32 + 1e-12).log10()
}

// Mengembalikan (level noise, level ruangan) dalam dB relatif mikrofon.
fn measure_level(out_id: &str, vol: u32) -> Result<(f32, f32), String> {
    let en = Enumerator::new()?;
    let mic = en.default_device(1)?.client()?;
    mic.initialize(FLAGS, 2_000_000, &win::float_format(1, RATE))?;
    let cc = mic.capture_service()?;
    let dev = en.get(out_id)?;
    if let Ok(ev) = dev.endpoint_volume() {
        let _ = ev.set_volume(vol as f32 / 100.0);
        let _ = ev.set_mute(false);
    }
    let cl = dev.client()?;
    cl.initialize(FLAGS, 2_000_000, &win::float_format(2, RATE))?;
    let rc = cl.render_service()?;
    rc.write(&hush(PAD as usize))?;
    mic.start()?;
    cl.start()?;
    let mut rec: Vec<f32> = Vec::new();
    let mut shape = Band::default();
    let mut seed = 0x2545_f491u32;
    let t0 = Instant::now();
    let run = (|| -> Result<(), String> {
        while t0.elapsed().as_millis() < 4800 {
            while let Some(p) = cc.read(4)? {
                if p.silent {
                    rec.extend(std::iter::repeat(0.0f32).take(p.frames as usize));
                } else {
                    for c in p.data.chunks_exact(4) {
                        rec.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
                    }
                }
            }
            let need = PAD - cl.padding()? as i64;
            if need > 0 {
                let ms = t0.elapsed().as_millis() as f32;
                if (1500.0..4500.0).contains(&ms) {
                    let fade = ((ms - 1500.0) / 200.0).min((4500.0 - ms) / 200.0).clamp(0.0, 1.0);
                    let buf: Vec<[f32; 2]> = (0..need)
                        .map(|_| {
                            seed ^= seed << 13;
                            seed ^= seed >> 17;
                            seed ^= seed << 5;
                            let white = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                            let v = shape.step(white) * 0.35 * fade;
                            [v, v]
                        })
                        .collect();
                    rc.write(&buf)?;
                } else {
                    rc.write(&hush(need as usize))?;
                }
            }
            sleep(Duration::from_millis(3));
        }
        Ok(())
    })();
    let _ = cl.stop();
    let _ = mic.stop();
    run?;
    let at = |s: f32| (s * RATE as f32) as usize;
    if rec.len() < at(4.2) {
        return Err(String::from("mikrofon tidak memberi cukup data"));
    }
    let mut f = Band::default();
    let x: Vec<f32> = rec.iter().map(|&v| f.step(v)).collect();
    Ok((db(&x[at(2.4)..at(4.2)]), db(&x[at(0.5)..at(1.4)])))
}

pub fn run_level(cfg: &mut Config, names: &[String; 3], log: &mut dyn FnMut(&str)) {
    log("Menyamakan volume: duduk tenang, laptop di posisi dengarmu.");
    let mut found: Vec<(usize, f32)> = Vec::new();
    for i in 0..3 {
        if cfg.out[i].is_empty() && cfg.out_name[i].is_empty() {
            continue;
        }
        log(&format!("Mengukur volume output {} ({}) ...", i + 1, names[i]));
        let r = match win::resolve_dev(&cfg.out[i], &cfg.out_name[i]) {
            Some(d) => measure_level(&d.id, cfg.vol),
            None => Err(String::from("perangkat tidak ditemukan")),
        };
        match r {
            Ok((level, room)) if level - room >= 10.0 => found.push((i, level)),
            Ok(_) => {
                log("  noise kurang terdengar di atas suara ruangan. Volume tidak diubah.");
                return;
            }
            Err(e) => {
                log(&format!("  gagal: {}. Volume tidak diubah.", e));
                return;
            }
        }
    }
    if found.len() < 2 {
        log("Butuh minimal 2 output untuk disamakan.");
        return;
    }
    let min = found.iter().map(|x| x.1).fold(f32::MAX, f32::min);
    cfg.gain = [0; 3];
    for (i, level) in found {
        let g = (min - level).max(-20.0);
        cfg.gain[i] = (g * 100.0).round() as i32;
        log(&format!("  output {}: diredam {:.1} dB", i + 1, -g));
    }
}

pub fn run(cfg: &mut Config, names: &[String; 3], only: Option<usize>, log: &mut dyn FnMut(&str)) {
    log("Kalibrasi memakai mikrofon laptop. Ruangan tenang, volume cukup, dekatkan semua output ke mikrofon.");
    let en = match Enumerator::new() {
        Ok(e) => e,
        Err(e) => {
            log(&format!("  gagal: {}", e));
            return;
        }
    };
    for i in 0..3 {
        if let Some(o) = only {
            if o != i {
                continue;
            }
        }
        if cfg.out[i].is_empty() && cfg.out_name[i].is_empty() {
            continue;
        }
        log(&format!("Mengukur output {} ({}) ...", i + 1, names[i]));
        let r = match win::resolve_in(&en, &cfg.out[i], &cfg.out_name[i]) {
            Some(d) => {
                cfg.out[i] = d.id.clone();
                measure_loud(&d.id, log)
            }
            None => Err(String::from("perangkat tidak ditemukan")),
        };
        match r {
            Ok(us) => {
                log(&format!("  latensi {:.1} ms", us as f64 / 1000.0));
                cfg.lo[i] = Some(us);
            }
            Err(e) => log(&format!("  gagal: {}", e)),
        }
    }
}
