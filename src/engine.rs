use crate::config::Config;
use crate::dsp::{self, Frame, Resampler, Ring, RATE};
use crate::win::{self, AudioClient, Enumerator, RenderClient};
use std::array::from_fn;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const BASE_US: i64 = 80_000;
pub const MIN_Q_US: i64 = 50_000;
pub const PAD_FRAMES: i64 = 1440;
const FLAGS_RENDER: u32 = 0x8000_0000 | 0x0800_0000;
const FLAG_LOOPBACK: u32 = 0x0002_0000;

pub struct Shared {
    pub stop: AtomicBool,
    pub epoch: AtomicU64,
    pub lo: [AtomicI64; 3],
    pub lo_known: [AtomicBool; 3],
    pub trim: [AtomicI64; 3],
    pub active: [AtomicBool; 3],
    pub qus: [AtomicI64; 3],
    pub mute: AtomicBool, pub cap_active: AtomicBool,
    pub solo: AtomicI32,
    pub vol: AtomicUsize,
    pub channels: AtomicUsize,
    pub ring: Mutex<Ring>,
    pub log: Mutex<Vec<String>>,
}

impl Shared {
    pub fn new(cfg: &Config) -> Shared {
        Shared {
            stop: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
            lo: from_fn(|i| AtomicI64::new(cfg.lo[i].unwrap_or(0))),
            lo_known: from_fn(|i| AtomicBool::new(cfg.lo[i].is_some())),
            trim: from_fn(|i| AtomicI64::new(cfg.trim[i])),
            active: from_fn(|_| AtomicBool::new(false)),
            qus: from_fn(|_| AtomicI64::new(0)),
            mute: AtomicBool::new(false), cap_active: AtomicBool::new(false),
            solo: AtomicI32::new(-1),
            vol: AtomicUsize::new(cfg.vol.min(100) as usize),
            channels: AtomicUsize::new(0),
            ring: Mutex::new(Ring::new()),
            log: Mutex::new(Vec::new()),
        }
    }

    pub fn note(&self, s: String) {
        tracing::info!(target: "engine", "{}", s);
        let mut l = self.log.lock().unwrap();
        if l.len() >= 30 {
            l.remove(0);
        }
        l.push(s);
    }

    pub fn target_us(&self, i: usize) -> i64 {
        let mut mx = i64::MIN;
        for k in 0..3 {
            if self.active[k].load(Relaxed) {
                mx = mx.max(self.lo[k].load(Relaxed));
            }
        }
        let own = self.lo[i].load(Relaxed);
        if mx == i64::MIN {
            mx = own;
        }
        (mx - own + BASE_US + self.trim[i].load(Relaxed)).max(MIN_Q_US)
    }
}

pub struct Engine {
    pub sh: Arc<Shared>,
    th: Vec<JoinHandle<()>>,
}

impl Engine {
    pub fn start(cfg: &Config) -> Engine {
        let sh = Arc::new(Shared::new(cfg));
        let mut th = Vec::new();
        apply_mix(&sh, cfg);
        {
            let s = sh.clone();
            let (id, name) = (cfg.capture.clone(), cfg.cap_name.clone());
            th.push(thread::spawn(move || capture_thread(s, id, name)));
        }
        for i in 0..3 {
            if cfg.out[i].is_empty() && cfg.out_name[i].is_empty() { continue; }
            let s = sh.clone();
            let (id, name) = (cfg.out[i].clone(), cfg.out_name[i].clone());
            th.push(thread::spawn(move || render_thread(s, i, id, name)));
        }
        if !cfg.out[2].is_empty() || !cfg.out_name[2].is_empty() {
            let s = sh.clone();
            let (id, name) = (cfg.out[2].clone(), cfg.out_name[2].clone());
            th.push(thread::spawn(move || auto_thread(s, id, name)));
        }
        {
            let s = sh.clone();
            let outs: Vec<(usize, String, String)> = (0..3)
                .filter(|&i| !cfg.out[i].is_empty() || !cfg.out_name[i].is_empty())
                .map(|i| (i, cfg.out[i].clone(), cfg.out_name[i].clone()))
                .collect();
            th.push(thread::spawn(move || pair_thread(s, outs)));
        }
        Engine { sh, th }
    }

    pub fn stop(self) {
        self.sh.stop.store(true, Relaxed);
        for h in self.th {
            let _ = h.join();
        }
    }

    pub fn set_mix(&self, cfg: &Config) {
        apply_mix(&self.sh, cfg);
    }


    pub fn set_trim(&self, i: usize, us: i64) {
        self.sh.trim[i].store(us, Relaxed);
        self.sh.epoch.fetch_add(1, Relaxed);
    }

    pub fn solo(&self, out: Option<usize>) {
        self.sh.solo.store(out.map(|i| i as i32).unwrap_or(-1), Relaxed);
    }

    pub fn status(&self, names: &[String; 3]) -> String {
        let sh = &self.sh;
        let mut s = String::new();
        s.push_str(&format!(
            "Sumber loopback: {} | {} kanal\n",
            if sh.cap_active.load(Relaxed) { "aktif" } else { "tidak aktif" },
            sh.channels.load(Relaxed)
        ));
        for i in 0..3 {
            s.push_str(&format!(
                "Output {}: {} | {} | latensi {:.1} ms{} | trim {:+.1} ms | antrean {:.1} ms\n",
                i + 1,
                if names[i].is_empty() { "tidak dipakai" } else { &names[i] },
                if sh.active[i].load(Relaxed) { "aktif" } else { "tidak aktif" },
                sh.lo[i].load(Relaxed) as f64 / 1000.0,
                if sh.lo_known[i].load(Relaxed) { " (terkalibrasi)" } else { " (perkiraan)" },
                sh.trim[i].load(Relaxed) as f64 / 1000.0,
                sh.qus[i].load(Relaxed) as f64 / 1000.0,
            ));
        }
        s.push_str(&format!(
            "Master volume (volume input): {:.0}%\n",
            dsp::INPUT_GAIN.load(Relaxed) as f32 / 10.0
        ));
        let wet = sh.ring.lock().unwrap().wet();
        s.push_str(&format!(
            "Reverb stadion: {}\n",
            if wet > 0.0 { format!("{:.0}%", wet * 100.0) } else { String::from("mati") }
        ));
        let solo = sh.solo.load(Relaxed);
        if solo >= 0 {
            s.push_str(&format!("Kalibrasi manual: hanya output {} yang berbunyi\n", solo + 1));
        }
        let l = sh.log.lock().unwrap();
        for m in l.iter().rev().take(5).rev() {
            s.push_str(&format!("  log: {}\n", m));
        }
        s
    }
}

fn apply_mix(sh: &Shared, cfg: &Config) {
    let mut ring = sh.ring.lock().unwrap();
    ring.set_mix(
        cfg.mode, !cfg.out[1].is_empty(),
        cfg.cutoff as f64,
        cfg.side as f32 / 100.0,
        cfg.bass as f32 / 100.0,
    );
    ring.set_verb(
        cfg.verb as f32 / 100.0,
        cfg.vsize as f32 / 100.0,
        cfg.vdamp as f32 / 100.0,
        cfg.vpre,
    );
}

fn nap(sh: &Shared, ms: u64) {
    let mut left = ms;
    while left > 0 && !sh.stop.load(Relaxed) {
        let d = left.min(50);
        thread::sleep(Duration::from_millis(d));
        left -= d;
    }
}

fn missing(what: &str, id: &str, name: &str) -> String {
    let label = if name.is_empty() { id } else { name };
    format!("{}: perangkat {} tidak ditemukan", what, label)
}

fn auto_thread(sh: Arc<Shared>, id: String, name: String) {
    win::com_init();
    loop {
        nap(&sh, 5 * 60_000);
        if sh.stop.load(Relaxed) { break; }
        if !sh.active[2].load(Relaxed) { continue; }
        sh.mute.store(true, Relaxed);
        let r = match win::resolve_dev(&id, &name) {
            Some(d) => crate::calib::measure(&d.id),
            None => Err(missing("auto kalibrasi", &id, &name)),
        };
        sh.mute.store(false, Relaxed);
        match r {
            Ok(us) => { if !sh.lo_known[2].load(Relaxed) || (us - sh.lo[2].load(Relaxed)).abs() > 10_000 { sh.lo[2].store(us, Relaxed); sh.lo_known[2].store(true, Relaxed); sh.epoch.fetch_add(1, Relaxed); } sh.note(format!("auto kalibrasi: {:.1} ms", us as f64 / 1000.0)); }
            Err(e) => sh.note(format!("auto kalibrasi gagal: {}", e)),
        }
    }
    win::com_uninit();
}

fn pair_thread(sh: Arc<Shared>, outs: Vec<(usize, String, String)>) {
    win::com_init();
    let targets: Vec<(usize, String, String, String)> = outs
        .into_iter()
        .filter_map(|(i, id, name)| {
            let kw = crate::bt::keyword(&name);
            if kw.is_empty() || kw.contains("realtek") || kw.contains("cable") {
                None
            } else {
                Some((i, id, name, kw))
            }
        })
        .collect();
    if !targets.is_empty() {
        let mut backoff = 10u64;
        let mut cleaned = vec![false; targets.len()];
        let mut last_forget: Option<Instant> = None;
        while !sh.stop.load(Relaxed) {
            let mut missing: Vec<String> = Vec::new();
            let mut to_clean: Vec<String> = Vec::new();
            for (ti, (i, id, name, kw)) in targets.iter().enumerate() {
                if sh.active[*i].load(Relaxed) {
                    if !cleaned[ti] {
                        cleaned[ti] = true;
                        to_clean.push(kw.clone());
                    }
                    continue;
                }
                if win::resolve_dev(id, name).is_some() {
                    continue;
                }
                cleaned[ti] = false;
                missing.push(kw.clone());
            }
            if !to_clean.is_empty() {
                let removed = crate::bt::cleanup_stale(&to_clean, &sh.stop);
                if removed > 0 {
                    sh.note(format!("auto-pair: {} riwayat Bluetooth lama bernama sama dihapus", removed));
                }
            }
            if missing.is_empty() {
                backoff = 10;
                nap(&sh, 1000);
                continue;
            }
            let known = crate::bt::ensure_audio(&missing);
            if !known.is_empty() {
                let mut ready = false;
                let mut broken: Vec<String> = Vec::new();
                for f in known {
                    sh.note(format!("auto-pair {}: {}", f.name, f.detail));
                    ready |= f.ok;
                    if !f.ok {
                        broken.push(crate::bt::keyword(&f.name));
                    }
                }
                if !broken.is_empty()
                    && last_forget.map(|t| t.elapsed() > Duration::from_secs(300)).unwrap_or(true)
                {
                    last_forget = Some(Instant::now());
                    if crate::bt::forget(&broken) > 0 {
                        sh.note(String::from("auto-pair: pairing Bluetooth rusak dihapus otomatis; nyalakan perangkat dan aktifkan mode pairing"));
                    }
                }
                if ready {
                    backoff = 10;
                    nap(&sh, 3000);
                    continue;
                }
            }
            match crate::bt::scan_and_pair(&missing) {
                Ok(found) if !found.is_empty() => {
                    let mut ready = false;
                    for f in found {
                        sh.note(format!("auto-pair {}: {}", f.name, f.detail));
                        ready |= f.ok;
                    }
                    if ready {
                        backoff = 10;
                        nap(&sh, 3000);
                        continue;
                    }
                }
                Ok(_) => {
                    let paired = crate::bt::pair_unpaired(&missing, &sh.stop);
                    if paired.is_empty() {
                        sh.note(format!(
                            "auto-pair: {} belum ditemukan saat pemindaian; nyalakan perangkat dan aktifkan mode pairing",
                            missing.join(", ")
                        ));
                    } else {
                        let mut ready = false;
                        for f in paired {
                            sh.note(format!("auto-pair {}: {}", f.name, f.detail));
                            ready |= f.ok;
                        }
                        if ready {
                            backoff = 10;
                            nap(&sh, 3000);
                            continue;
                        }
                    }
                }
                Err(e) => sh.note(format!("auto-pair: {}", e)),
            }
            let broken = crate::bt::broken_records(&missing);
            if !broken.is_empty()
                && last_forget.map(|t| t.elapsed() > Duration::from_secs(300)).unwrap_or(true)
            {
                last_forget = Some(Instant::now());
                if crate::bt::forget(&missing) > 0 {
                    sh.note(format!(
                        "auto-pair: record Bluetooth {} tanpa layanan audio dihapus otomatis; aktifkan mode pairing untuk memasangkan ulang",
                        broken.join(", ")
                    ));
                }
            }
            backoff = (backoff * 2).min(60);
            nap(&sh, backoff * 1000);
        }
    }
    win::com_uninit();
}

fn capture_thread(sh: Arc<Shared>, id: String, name: String) {
    win::com_init();
    win::pro_audio();
    while !sh.stop.load(Relaxed) {
        match win::resolve_dev(&id, &name) {
            Some(d) => {
                if let Err(e) = capture_session(&sh, &d.id) {
                    sh.note(format!("capture: {}", e));
                }
            }
            None => sh.note(missing("capture", &id, &name)),
        }
        sh.cap_active.store(false, Relaxed);
        nap(&sh, 1500);
    }
    win::com_uninit();
}

fn capture_session(sh: &Arc<Shared>, id: &str) -> Result<(), String> {
    let en = Enumerator::new()?;
    let dev = en.get(id)?;
    let ev = dev.endpoint_volume().ok();
    let cl = dev.client()?;
    let mf = cl.mix_format()?;
    cl.initialize(FLAG_LOOPBACK, 2_000_000, mf.ptr())?;
    let cc = cl.capture_service()?;
    cl.start()?;
    sh.cap_active.store(true, Relaxed);
    let fmt = mf.fmt;
    sh.channels.store(fmt.ch, Relaxed);
    let mut rs = Resampler::new(fmt.rate);
    let mut delivered: u64 = 0;
    let mut anchor_t = Instant::now();
    let mut anchor_d: u64 = 0;
    let mut scratch: Vec<Frame> = Vec::new();
    let mut out: Vec<Frame> = Vec::new();
    let mut last_poll = Instant::now() - Duration::from_millis(200);
    let result = (|| -> Result<(), String> {
        while !sh.stop.load(Relaxed) {
            if last_poll.elapsed() >= Duration::from_millis(100) {
                last_poll = Instant::now();
                if let Some(ev) = &ev {
                    let v = ev.volume().unwrap_or(1.0).clamp(0.0, 1.0);
                    let muted = ev.muted().unwrap_or(false);
                    let g = if muted { 0 } else { (v * 1000.0).round() as u32 };
                    dsp::INPUT_GAIN.store(g, Relaxed);
                }
            }
            let mut got = false;
            while let Some(p) = cc.read(fmt.block)? {
                got = true;
                scratch.clear();
                out.clear();
                dsp::decode(&p.data, p.frames as usize, &fmt, p.silent, &mut scratch);
                rs.process(&scratch, &mut out);
                sh.ring.lock().unwrap().push(&out);
                delivered += out.len() as u64;
            }
            if got {
                anchor_t = Instant::now();
                anchor_d = delivered;
            } else {
                let want = anchor_d + (anchor_t.elapsed().as_secs_f64() * RATE as f64) as u64;
                if want > delivered + 960 {
                    let n = (want - delivered) as usize;
                    let zeros = vec![[0.0f32; 6]; n];
                    sh.ring.lock().unwrap().push(&zeros);
                    delivered += n as u64;
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    })();
    let _ = cl.stop();
    result
}

fn render_thread(sh: Arc<Shared>, i: usize, id: String, name: String) {
    win::com_init();
    win::pro_audio();
    while !sh.stop.load(Relaxed) {
        match win::resolve_dev(&id, &name) {
            Some(d) => {
                if let Err(e) = render_session(&sh, i, &d.id) {
                    sh.note(format!("output {}: {}", i + 1, e));
                }
            }
            None => sh.note(missing(&format!("output {}", i + 1), &id, &name)),
        }
        if sh.active[i].swap(false, Relaxed) {
            sh.epoch.fetch_add(1, Relaxed);
        }
        nap(&sh, 1500);
    }
    win::com_uninit();
}

fn render_session(sh: &Arc<Shared>, i: usize, id: &str) -> Result<(), String> {
    let en = Enumerator::new()?;
    let dev = en.get(id)?;
    if let Ok(ev) = dev.endpoint_volume() {
        let _ = ev.set_volume(sh.vol.load(Relaxed) as f32 / 100.0);
        let _ = ev.set_mute(false);
    }
    let cl = dev.client()?;
    let fmt = win::float_format(2, RATE);
    cl.initialize(FLAGS_RENDER, 2_000_000, &fmt)?;
    let buf = cl.buffer_size()? as i64;
    let rc = cl.render_service()?;
    if !sh.lo_known[i].load(Relaxed) {
        let l = cl.stream_latency()? / 10;
        sh.lo[i].store(l.max(0), Relaxed);
    }
    rc.write(&vec![[0.0f32; 2]; PAD_FRAMES as usize])?;
    cl.start()?;
    sh.active[i].store(true, Relaxed);
    sh.epoch.fetch_add(1, Relaxed);
    let result = pump(sh, i, &cl, &rc, buf);
    let _ = cl.stop();
    result
}

fn pump(sh: &Arc<Shared>, i: usize, cl: &AudioClient, rc: &RenderClient, buf: i64) -> Result<(), String> {
    let mut pos = 0f64;
    let mut ema = 0f64;
    let mut last = u64::MAX;
    let mut redo = false;
    while !sh.stop.load(Relaxed) {
        let padding = cl.padding()? as i64;
        let need = PAD_FRAMES - padding;
        if need > 0 && need <= buf - padding {
            let target = sh.target_us(i) as f64 * RATE as f64 / 1_000_000.0;
            let ep = sh.epoch.load(Relaxed);
            let n = need as usize;
            let mut frames: Vec<[f32; 2]> = Vec::with_capacity(n);
            let lag;
            {
                let ring = sh.ring.lock().unwrap();
                let head = ring.head as f64;
                if ep != last || redo {
                    pos = head - (target - padding as f64);
                    ema = 0.0;
                    last = ep;
                    redo = false;
                }
                let mut l = head - pos + padding as f64;
                let err = l - target;
                if err.abs() > 4800.0 {
                    pos = head - (target - padding as f64);
                    ema = 0.0;
                    l = target;
                } else {
                    ema += 0.01 * (err - ema);
                }
                let step = 1.0 + (ema / (RATE as f64 * 2.0)).clamp(-0.004, 0.004);
                let oldest = ring.oldest() as f64;
                if pos < oldest {
                    pos = oldest;
                }
                for _ in 0..n {
                    if pos + 2.0 < head {
                        frames.push(ring.at(pos, i));
                        pos += step;
                    } else {
                        frames.push([0.0; 2]);
                        redo = true;
                    }
                }
                lag = l;
            }
            let solo = sh.solo.load(Relaxed);
            if sh.mute.load(Relaxed) || (solo >= 0 && solo != i as i32) { frames.fill([0.0; 2]); } rc.write(&frames)?;
            sh.qus[i].store((lag * 1_000_000.0 / RATE as f64) as i64, Relaxed);
        }
        thread::sleep(Duration::from_millis(4));
    }
    Ok(())
}
