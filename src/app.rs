use crate::calib;
use crate::config::{self, Config};
use crate::dsp;
use crate::engine::Engine;
use crate::win::{self, DeviceInfo, Enumerator};
use gpui::{Context, FocusHandle, KeyDownEvent, Subscription, Window};
use std::array::from_fn;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Trim,
    Mix,
    Reverb,
    Master,
    Devices,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Trim,
    Master,
    Cutoff,
    Side,
    Bass,
    Verb,
    Vsize,
    Vdamp,
    Vpre,
}

#[derive(Clone)]
pub struct LogSink(Arc<Mutex<Vec<String>>>);

impl LogSink {
    pub fn new() -> LogSink {
        LogSink(Arc::new(Mutex::new(Vec::new())))
    }

    pub fn push(&self, s: String) {
        tracing::info!("{}", s);
        if let Ok(mut g) = self.0.lock() {
            g.push(s);
            if g.len() > 400 {
                let d = g.len() - 400;
                g.drain(..d);
            }
        }
    }

    pub fn drain(&self) -> Vec<String> {
        if let Ok(mut g) = self.0.lock() {
            std::mem::take(&mut *g)
        } else {
            Vec::new()
        }
    }
}

pub struct TrimState {
    pub out: usize,
    pub solo: bool,
    pub tick_on: Arc<AtomicBool>,
}

pub struct DevicePick {
    pub list: Vec<DeviceInfo>,
    pub cap: Option<usize>,
    pub out: [Option<usize>; 3],
    pub err: String,
}

pub struct TripleSyncApp {
    pub cfg: Config,
    pub names: [String; 3],
    pub engine: Option<Engine>,
    rt: tokio::runtime::Handle,
    pub logs: Vec<String>,
    sink: LogSink,
    pub panel: Panel,
    pub focus: FocusHandle,
    pub field: Option<Field>,
    pub buf: String,
    pub trim: TrimState,
    pub pick: DevicePick,
    pub busy: Option<String>,
    calib_rx: Option<Receiver<Config>>,
    pub default_ok: bool,
    pub status: String,
    shut_down: bool,
    _subs: Vec<Subscription>,
}

pub fn auto_cfg(list: &[DeviceInfo]) -> Option<Config> {
    let cn = |d: &DeviceInfo| win::clean_name(&d.name);
    let starts = |d: &DeviceInfo, a: &str| cn(d).starts_with(a);
    let has = |d: &DeviceInfo, b: &str| cn(d).contains(b);
    let src = list.iter().find(|d| starts(d, "cable input"))?;
    let main = list
        .iter()
        .find(|d| starts(d, "speakers") && has(d, "realtek"))
        .or_else(|| list.iter().find(|d| starts(d, "speakers") && !has(d, "cable") && !has(d, "virtual")))?;
    let sur = list
        .iter()
        .find(|d| starts(d, "headphones") && has(d, "viv"))
        .or_else(|| list.iter().find(|d| starts(d, "headphones") && !has(d, "realtek")))?;
    let aux = list.iter().find(|d| starts(d, "headphones") && has(d, "realtek"));
    if main.id == sur.id || src.id == main.id || src.id == sur.id {
        return None;
    }
    let mut c = Config::new(
        src.id.clone(),
        [
            main.id.clone(),
            aux.map(|d| d.id.clone()).unwrap_or_default(),
            sur.id.clone(),
        ],
    );
    c.cap_name = src.name.clone();
    c.out_name = [
        main.name.clone(),
        aux.map(|d| d.name.clone()).unwrap_or_default(),
        sur.name.clone(),
    ];
    Some(c)
}

pub fn names_of(en: &Enumerator, cfg: &Config) -> [String; 3] {
    from_fn(|i| {
        if cfg.out[i].is_empty() && cfg.out_name[i].is_empty() {
            String::new()
        } else {
            match win::resolve_in(en, &cfg.out[i], &cfg.out_name[i]) {
                Some(d) => d.name,
                None => {
                    if cfg.out_name[i].is_empty() {
                        String::from("?")
                    } else {
                        format!("{} (tidak terhubung)", cfg.out_name[i])
                    }
                }
            }
        }
    })
}

pub fn valid(en: &Enumerator, cfg: &Config) -> bool {
    let have = |i: usize| !cfg.out[i].is_empty() || !cfg.out_name[i].is_empty();
    let ok = |id: &str, name: &str| win::resolve_in(en, id, name).is_some() || !name.is_empty();
    ok(&cfg.capture, &cfg.cap_name)
        && have(0)
        && ok(&cfg.out[0], &cfg.out_name[0])
        && (!have(1) || ok(&cfg.out[1], &cfg.out_name[1]))
        && have(2)
        && ok(&cfg.out[2], &cfg.out_name[2])
}

pub fn refresh(en: &Enumerator, cfg: &mut Config) {
    if let Some(d) = win::resolve_in(en, &cfg.capture, &cfg.cap_name) {
        cfg.capture = d.id;
        cfg.cap_name = d.name;
    }
    for i in 0..3 {
        if cfg.out[i].is_empty() && cfg.out_name[i].is_empty() {
            continue;
        }
        if let Some(d) = win::resolve_in(en, &cfg.out[i], &cfg.out_name[i]) {
            cfg.out[i] = d.id;
            cfg.out_name[i] = d.name;
        }
    }
}

impl TripleSyncApp {
    pub fn new(cx: &mut Context<Self>, rt: tokio::runtime::Handle, mut cfg: Option<Config>, list: Vec<DeviceInfo>) -> Self {
        let focus = cx.focus_handle();
        let mut app = TripleSyncApp {
            cfg: Config::default(),
            names: [String::new(), String::new(), String::new()],
            engine: None,
            rt,
            logs: Vec::new(),
            sink: LogSink::new(),
            panel: Panel::Trim,
            focus,
            field: None,
            buf: String::new(),
            trim: TrimState { out: 0, solo: false, tick_on: Arc::new(AtomicBool::new(false)) },
            pick: DevicePick { list, cap: None, out: [None; 3], err: String::new() },
            busy: None,
            calib_rx: None,
            default_ok: true,
            status: String::new(),
            shut_down: false,
            _subs: Vec::new(),
        };
        if let Some(mut c) = cfg.take() {
            if let Ok(en) = Enumerator::new() {
                refresh(&en, &mut c);
                app.names = names_of(&en, &c);
            }
            app.cfg = c;
            let show = |s: &str| if s.is_empty() { String::from("-") } else { s.to_string() };
            app.log(format!(
                "Konfigurasi dimuat: sumber {}, output {} / {} / {}.",
                show(&app.cfg.cap_name),
                show(&app.names[0]),
                show(&app.names[1]),
                show(&app.names[2])
            ));
            if app.cfg.autodef != 0 {
                if let Some(prev) = win::capture_to_default(&app.cfg.capture, &app.cfg.cap_name) {
                    app.log(format!(
                        "Default output Windows otomatis dipindah ke {} (sebelumnya {}); akan dikembalikan saat aplikasi keluar.",
                        app.cfg.cap_name, prev
                    ));
                }
                if win::ensure_input_volume(&app.cfg.capture) {
                    app.log(format!(
                        "Volume input {} tadinya 0%/mute; disetel ke 100%. Atur master pakai tombol volume Windows (F2/F3).",
                        app.cfg.cap_name
                    ));
                }
                app.log("Perangkat sumber sebaiknya tidak menghasilkan suara sendiri (kabel virtual atau monitor tanpa speaker).");
            }
            if let Err(e) = app.cfg.save() {
                app.log(e);
            }
            app.start_engine();
        } else {
            app.panel = Panel::Devices;
            app.log("Konfigurasi tersimpan belum ada atau perangkatnya belum lengkap. Pilih perangkat di panel Perangkat.");
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                if this.update(cx, |this, cx| { this.tick(); cx.notify(); }).is_err() {
                    break;
                }
            }
        })
        .detach();
        let sub = cx.on_app_quit(|this, _cx| {
            this.shutdown();
            async {}
        });
        app._subs.push(sub);
        app.tick();
        app
    }

    pub fn log(&mut self, msg: impl Into<String>) {
        self.sink.push(msg.into());
        self.drain_logs();
    }

    fn drain_logs(&mut self) {
        let mut v = self.sink.drain();
        if v.is_empty() {
            return;
        }
        self.logs.append(&mut v);
        if self.logs.len() > 300 {
            let d = self.logs.len() - 300;
            self.logs.drain(..d);
        }
    }

    pub fn start_engine(&mut self) {
        if self.cfg.capture.is_empty() && self.cfg.cap_name.is_empty() {
            return;
        }
        self.engine = Some(Engine::start(&self.cfg));
        self.log("Engine audio dimulai.");
    }

    pub fn stop_engine(&mut self, sync: bool) {
        self.trim.tick_on.store(false, Relaxed);
        self.trim.solo = false;
        if let Some(e) = self.engine.take() {
            e.solo(None);
            if sync {
                for i in 0..3 {
                    self.cfg.trim[i] = e.sh.trim[i].load(Relaxed);
                    if e.sh.lo_known[i].load(Relaxed) {
                        self.cfg.lo[i] = Some(e.sh.lo[i].load(Relaxed));
                    }
                }
            }
            e.stop();
        }
    }

    pub fn toggle_autocal(&mut self) {
        let running = self.engine.is_some();
        self.stop_engine(true);
        self.cfg.autocal = if self.cfg.autocal != 0 { 0 } else { 1 };
        if let Err(e) = self.cfg.save() {
            self.log(e);
        }
        if running {
            self.start_engine();
        }
    }

    pub fn sync_cfg(&mut self) {
        if let Some(e) = &self.engine {
            for i in 0..3 {
                self.cfg.trim[i] = e.sh.trim[i].load(Relaxed);
                if e.sh.lo_known[i].load(Relaxed) {
                    self.cfg.lo[i] = Some(e.sh.lo[i].load(Relaxed));
                }
            }
        }
    }

    pub fn tick(&mut self) {
        self.drain_logs();
        if !self.cfg.capture.is_empty() || !self.cfg.cap_name.is_empty() {
            if let Ok(en) = Enumerator::new() {
                self.names = names_of(&en, &self.cfg);
                self.default_ok = en
                    .default_device(0)
                    .ok()
                    .and_then(|d| d.id().ok())
                    .map(|id| id.eq_ignore_ascii_case(&self.cfg.capture))
                    .unwrap_or(true);
                if !self.default_ok
                    && self.cfg.autodef != 0
                    && win::keep_default(&self.cfg.capture, &self.cfg.cap_name)
                {
                    self.default_ok = true;
                    self.log("Default output direbut perangkat lain; dikembalikan ke CABLE Input.");
                }
            }
        } else {
            self.default_ok = true;
        }
        if let Some(rx) = &self.calib_rx {
            let res = rx.try_recv();
            match res {
                Ok(newcfg) => {
                    self.calib_rx = None;
                    self.busy = None;
                    self.cfg = newcfg;
                    if let Err(e) = self.cfg.save() {
                        self.log(e);
                    }
                    self.log("Kalibrasi selesai. Konfigurasi tersimpan.");
                    self.start_engine();
                }
                Err(TryRecvError::Disconnected) => {
                    self.calib_rx = None;
                    self.busy = None;
                    self.log("Kalibrasi gagal dijalankan.");
                    self.start_engine();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        self.status = match &self.engine {
            Some(e) => e.status(&self.names),
            None => {
                if let Some(b) = &self.busy {
                    format!("{} ...\nEngine audio berhenti sementara.", b)
                } else {
                    String::from("Engine audio tidak berjalan. Pilih perangkat di panel Perangkat.")
                }
            }
        };
    }

    pub fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.trim.tick_on.store(false, Relaxed);
        self.stop_engine(true);
        if let Some(name) = win::restore_default(&self.cfg.capture) {
            tracing::info!("Default output Windows dikembalikan ke {}.", name);
        }
        if let Ok(en) = Enumerator::new() {
            refresh(&en, &mut self.cfg);
        }
        if let Err(e) = self.cfg.save() {
            tracing::error!("{}", e);
        }
        tracing::info!("Aplikasi keluar.");
    }

    pub fn start_calib(&mut self, only: Option<usize>) {
        if self.busy.is_some() {
            return;
        }
        if self.cfg.capture.is_empty() && self.cfg.cap_name.is_empty() {
            self.log("Pilih perangkat terlebih dahulu.");
            return;
        }
        if let Some(o) = only {
            if self.cfg.out[o].is_empty() && self.cfg.out_name[o].is_empty() {
                self.log(format!("Output {} tidak dipakai.", o + 1));
                return;
            }
        }
        self.finish_trim();
        self.stop_engine(true);
        let label = match only {
            Some(o) => format!("Kalibrasi otomatis output {}", o + 1),
            None => String::from("Kalibrasi otomatis semua output"),
        };
        self.busy = Some(label.clone());
        self.log(format!("{} dimulai.", label));
        let mut c = self.cfg.clone();
        let names = self.names.clone();
        let sink = self.sink.clone();
        let (tx, rx) = mpsc::channel();
        self.rt.spawn_blocking(move || {
            let mut log = |line: &str| sink.push(line.to_string());
            calib::run(&mut c, &names, only, &mut log);
            let _ = tx.send(c);
        });
        self.calib_rx = Some(rx);
    }

    pub fn start_level(&mut self) {
        if self.busy.is_some() || self.engine.is_none() {
            return;
        }
        self.finish_trim();
        self.stop_engine(true);
        self.busy = Some(String::from("Menyamakan volume"));
        let mut c = self.cfg.clone();
        let names = self.names.clone();
        let sink = self.sink.clone();
        let (tx, rx) = mpsc::channel();
        self.rt.spawn_blocking(move || {
            let mut log = |line: &str| sink.push(line.to_string());
            calib::run_level(&mut c, &names, &mut log);
            let _ = tx.send(c);
        });
        self.calib_rx = Some(rx);
    }

    pub fn reset_level(&mut self) {
        self.stop_engine(true);
        self.cfg.gain = [0; 3];
        if let Err(e) = self.cfg.save() {
            self.log(e);
        }
        self.start_engine();
    }

    pub fn tone_test(&mut self) {
        let Some(e) = &self.engine else {
            self.log("Engine audio belum berjalan.");
            return;
        };
        let sh = e.sh.clone();
        self.rt.spawn(async move {
            for _ in 0..3 {
                sh.ring.lock().unwrap().arm_click(dsp::tick());
                tokio::time::sleep(Duration::from_millis(1200)).await;
            }
        });
        self.log("Memutar 3 bunyi klik. Semua output harus terdengar serempak.");
    }

    pub fn apply_mix(&mut self) {
        if let Some(e) = &self.engine {
            e.set_mix(&self.cfg);
        }
        if let Err(e) = self.cfg.save() {
            self.log(e);
        }
    }

    pub fn save_cfg(&mut self) {
        self.sync_cfg();
        match self.cfg.save() {
            Ok(_) => self.log("Tersimpan."),
            Err(e) => self.log(e),
        }
    }

    pub fn reset_trim(&mut self) {
        for i in 0..3 {
            self.cfg.trim[i] = 0;
            if let Some(e) = &self.engine {
                e.set_trim(i, 0);
            }
        }
        self.log("Trim semua output direset ke 0 ms.");
    }

    pub fn select_panel(&mut self, p: Panel) {
        if self.panel == Panel::Trim && p != Panel::Trim {
            self.finish_trim();
        }
        self.panel = p;
        if p == Panel::Devices {
            self.reload_devices();
        }
    }

    pub fn reload_devices(&mut self) {
        match win::list_devices(0) {
            Ok(list) => {
                let keep = |sel: Option<usize>| sel.filter(|&i| i < list.len());
                self.pick.cap = keep(self.pick.cap);
                self.pick.out = [keep(self.pick.out[0]), keep(self.pick.out[1]), keep(self.pick.out[2])];
                self.pick.list = list;
                self.pick.err.clear();
            }
            Err(e) => self.pick.err = e,
        }
    }

    pub fn auto_pick_devices(&mut self) {
        match auto_cfg(&self.pick.list) {
            Some(c) => {
                let idx = |id: &str| self.pick.list.iter().position(|d| d.id == id);
                self.pick.cap = idx(&c.capture);
                self.pick.out = [idx(&c.out[0]), idx(&c.out[1]), idx(&c.out[2])];
                self.pick.err.clear();
            }
            None => self.pick.err = String::from("Deteksi otomatis gagal; pilih perangkat secara manual."),
        }
    }

    pub fn apply_devices(&mut self) {
        let list = &self.pick.list;
        let (Some(cap), Some(o0), Some(o2)) = (self.pick.cap, self.pick.out[0], self.pick.out[2]) else {
            self.pick.err = String::from("Sumber, output utama, dan output surround wajib dipilih.");
            return;
        };
        let o1 = self.pick.out[1];
        let mut chosen = vec![cap, o0, o2];
        if let Some(a) = o1 {
            chosen.push(a);
        }
        let mut sorted = chosen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != chosen.len() {
            self.pick.err = String::from("Setiap peran harus memakai perangkat yang berbeda.");
            return;
        }
        let (Some(cap_d), Some(o0_d), Some(o2_d)) = (list.get(cap), list.get(o0), list.get(o2)) else {
            self.pick.err = String::from("Daftar perangkat berubah; muat ulang lalu pilih lagi.");
            return;
        };
        let o1_d = o1.and_then(|i| list.get(i));
        let old_capture = self.cfg.capture.clone();
        let mut nc = self.cfg.clone();
        nc.capture = cap_d.id.clone();
        nc.cap_name = cap_d.name.clone();
        nc.out[0] = o0_d.id.clone();
        nc.out_name[0] = o0_d.name.clone();
        match o1_d {
            Some(d) => {
                nc.out[1] = d.id.clone();
                nc.out_name[1] = d.name.clone();
            }
            None => {
                nc.out[1].clear();
                nc.out_name[1].clear();
            }
        }
        nc.out[2] = o2_d.id.clone();
        nc.out_name[2] = o2_d.name.clone();
        nc.lo = [None; 3];
        nc.gain = [0; 3];
        nc.trim = [0; 3];
        self.stop_engine(false);
        if let Some(name) = win::restore_default(&old_capture) {
            self.log(format!("Default output Windows dikembalikan ke {}.", name));
        }
        self.cfg = nc;
        if let Ok(en) = Enumerator::new() {
            refresh(&en, &mut self.cfg);
            self.names = names_of(&en, &self.cfg);
        }
        if self.cfg.autodef != 0 {
            if let Some(prev) = win::capture_to_default(&self.cfg.capture, &self.cfg.cap_name) {
                self.log(format!(
                    "Default output Windows otomatis dipindah ke {} (sebelumnya {}); akan dikembalikan saat aplikasi keluar.",
                    self.cfg.cap_name, prev
                ));
            }
            if win::ensure_input_volume(&self.cfg.capture) {
                self.log(format!("Volume input {} tadinya 0%/mute; disetel ke 100%.", self.cfg.cap_name));
            }
        }
        if let Err(e) = self.cfg.save() {
            self.log(e);
        }
        self.pick.err.clear();
        self.log("Perangkat baru diterapkan.");
        self.start_engine();
    }

    pub fn begin_field(&mut self, f: Field, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.field = Some(f);
        self.buf = self.field_value(f);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn field_value(&self, f: Field) -> String {
        match f {
            Field::Trim => {
                let us = self.cfg.trim[self.trim.out];
                if us % 1000 == 0 {
                    format!("{}", us / 1000)
                } else {
                    format!("{:.1}", us as f64 / 1000.0)
                }
            }
            Field::Master => dsp::MASTER.load(Relaxed).to_string(),
            Field::Cutoff => self.cfg.cutoff.to_string(),
            Field::Side => self.cfg.side.to_string(),
            Field::Bass => self.cfg.bass.to_string(),
            Field::Verb => self.cfg.verb.to_string(),
            Field::Vsize => self.cfg.vsize.to_string(),
            Field::Vdamp => self.cfg.vdamp.to_string(),
            Field::Vpre => self.cfg.vpre.to_string(),
        }
    }

    pub fn field_text(&self, f: Field) -> String {
        if self.field == Some(f) {
            if self.buf.is_empty() {
                String::from("_")
            } else {
                format!("{}_", self.buf)
            }
        } else {
            self.field_value(f)
        }
    }

    pub fn field_num(&self, f: Field) -> f64 {
        match f {
            Field::Trim => self.cfg.trim[self.trim.out] as f64 / 1000.0,
            Field::Master => dsp::MASTER.load(Relaxed) as f64,
            Field::Cutoff => self.cfg.cutoff as f64,
            Field::Side => self.cfg.side as f64,
            Field::Bass => self.cfg.bass as f64,
            Field::Verb => self.cfg.verb as f64,
            Field::Vsize => self.cfg.vsize as f64,
            Field::Vdamp => self.cfg.vdamp as f64,
            Field::Vpre => self.cfg.vpre as f64,
        }
    }

    pub fn nudge(&mut self, f: Field, delta: f64) {
        if self.busy.is_some() && f != Field::Master {
            return;
        }
        let v = self.field_num(f) + delta;
        self.set_field(f, v);
    }

    pub fn set_field(&mut self, f: Field, val: f64) {
        match f {
            Field::Trim => {
                let us = ((val * 1000.0).round() as i64).clamp(-500_000, 800_000);
                let i = self.trim.out;
                self.cfg.trim[i] = us;
                if let Some(e) = &self.engine {
                    e.set_trim(i, us);
                }
            }
            Field::Master => {
                let v = val.round().clamp(0.0, 100.0) as u32;
                dsp::MASTER.store(v, Relaxed);
                if fs::write(config::app_path("master.txt"), v.to_string()).is_err() {
                    self.log("Gagal menyimpan master volume.");
                }
            }
            Field::Cutoff => {
                self.cfg.cutoff = val.round().clamp(60.0, 400.0) as u32;
                self.apply_mix();
            }
            Field::Side => {
                self.cfg.side = val.round().clamp(0.0, 300.0) as u32;
                self.apply_mix();
            }
            Field::Bass => {
                self.cfg.bass = val.round().clamp(0.0, 300.0) as u32;
                self.apply_mix();
            }
            Field::Verb => {
                self.cfg.verb = val.round().clamp(0.0, 100.0) as u32;
                self.apply_mix();
            }
            Field::Vsize => {
                self.cfg.vsize = val.round().clamp(0.0, 100.0) as u32;
                self.apply_mix();
            }
            Field::Vdamp => {
                self.cfg.vdamp = val.round().clamp(0.0, 100.0) as u32;
                self.apply_mix();
            }
            Field::Vpre => {
                self.cfg.vpre = val.round().clamp(0.0, 150.0) as u32;
                self.apply_mix();
            }
        }
    }

    pub fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.field.is_none() {
            return;
        }
        match ev.keystroke.key.as_str() {
            "escape" => {
                self.field = None;
                self.buf.clear();
            }
            "enter" => {
                let parsed = self.buf.trim().parse::<f64>().ok();
                let f = self.field.take();
                self.buf.clear();
                if let (Some(f), Some(v)) = (f, parsed) {
                    self.set_field(f, v);
                }
            }
            "backspace" => {
                self.buf.pop();
            }
            _ => {
                if let Some(t) = &ev.keystroke.key_char {
                    for ch in t.chars() {
                        if ch.is_ascii_digit() || ch == '.' || (ch == '-' && self.buf.is_empty()) {
                            if self.buf.len() < 10 {
                                self.buf.push(ch);
                            }
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn set_mode(&mut self, m: u8) {
        if self.busy.is_some() {
            return;
        }
        self.cfg.mode = m.min(2);
        self.apply_mix();
        self.log(format!("Mode campuran diatur ke {}.", self.cfg.mode));
    }

    pub fn nudge_master(&mut self, delta: i32) {
        let v = dsp::MASTER.load(Relaxed) as i32 + delta;
        self.set_field(Field::Master, v as f64);
    }

    pub fn select_trim_out(&mut self, i: usize) {
        if i > 2 || (self.cfg.out[i].is_empty() && self.cfg.out_name[i].is_empty()) {
            return;
        }
        self.trim.out = i;
        if self.trim.solo {
            if let Some(e) = &self.engine {
                e.solo(Some(i));
            }
        }
    }

    pub fn adjust_trim(&mut self, delta_us: i64) {
        if self.busy.is_some() {
            return;
        }
        let cur = self.cfg.trim[self.trim.out];
        self.set_field(Field::Trim, (cur + delta_us) as f64 / 1000.0);
    }

    pub fn toggle_solo(&mut self) {
        if self.busy.is_some() {
            return;
        }
        self.trim.solo = !self.trim.solo;
        if let Some(e) = &self.engine {
            if self.trim.solo {
                e.solo(Some(self.trim.out));
            } else {
                e.solo(None);
            }
        }
    }

    pub fn toggle_tick(&mut self) {
        if self.busy.is_some() {
            return;
        }
        let on = !self.trim.tick_on.load(Relaxed);
        if on {
            let Some(e) = &self.engine else {
                self.log("Engine audio belum berjalan.");
                return;
            };
            let sh = e.sh.clone();
            let flag = self.trim.tick_on.clone();
            flag.store(true, Relaxed);
            self.rt.spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(1));
                loop {
                    tick.tick().await;
                    if !flag.load(Relaxed) {
                        break;
                    }
                    sh.ring.lock().unwrap().arm_click(dsp::tick());
                }
            });
            self.log("Bunyi tes berkala aktif tiap 1 detik.");
        } else {
            self.trim.tick_on.store(false, Relaxed);
            self.log("Bunyi tes berkala berhenti.");
        }
    }

    pub fn finish_trim(&mut self) {
        if self.panel != Panel::Trim && !self.trim.solo && !self.trim.tick_on.load(Relaxed) {
            return;
        }
        let was_active = self.panel == Panel::Trim || self.trim.solo || self.trim.tick_on.load(Relaxed);
        if !was_active {
            return;
        }
        self.trim.tick_on.store(false, Relaxed);
        if self.trim.solo {
            self.trim.solo = false;
            if let Some(e) = &self.engine {
                e.solo(None);
            }
        }
        self.field = None;
        self.buf.clear();
        self.sync_cfg();
        if let Err(e) = self.cfg.save() {
            self.log(e);
        }
    }
}
