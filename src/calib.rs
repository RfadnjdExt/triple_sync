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
