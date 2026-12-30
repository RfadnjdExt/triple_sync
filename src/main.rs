mod bt;
mod calib;
mod config;
mod dsp;
mod engine;
mod win;

use config::Config;
use engine::Engine;
use std::array::from_fn;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::{self, sleep};
use std::time::Duration;
use win::{DeviceInfo, Enumerator};

fn ask(p: &str) -> String {
    print!("{}", p);
    let _ = io::stdout().flush();
    let mut s = String::new();
    if io::stdin().read_line(&mut s).unwrap_or(0) == 0 {
        std::process::exit(0);
    }
    s.trim().to_string()
}

fn pick(p: &str, n: usize, used: &[usize]) -> usize {
    loop {
        match ask(p).parse::<usize>() {
            Ok(v) if v >= 1 && v <= n && !used.contains(&(v - 1)) => return v - 1,
            _ => println!("Pilihan tidak valid."),
        }
    }
}

fn auto_cfg(list: &[DeviceInfo]) -> Option<Config> {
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

fn setup(list: &[DeviceInfo]) -> Option<Config> {
    if list.len() < 3 {
        println!("Perangkat output aktif kurang dari 4 (ditemukan {}).", list.len());
        println!("Dibutuhkan 3 output sungguhan ditambah 1 perangkat sumber yang dijadikan Default di Windows,");
        println!("misalnya kabel audio virtual, agar suara tidak terputar dobel atau berulang (feedback).");
        println!("Sambungkan semua perangkat Bluetooth lebih dulu lalu jalankan ulang.");
        return None;
    }
    println!();
    println!("Perangkat output yang tersedia:");
    for (i, d) in list.iter().enumerate() {
        println!("  {}. {}", i + 1, d.name);
    }
    println!();
    if let Some(c) = auto_cfg(list) {
        let nm = |id: &str| list.iter().find(|d| d.id == id).map(|d| d.name.clone()).unwrap_or_else(|| String::from("-"));
        println!(
            "Terdeteksi otomatis:\n  Sumber   : {}\n  Utama    : {}\n  Tambahan : {}\n  Surround : {}",
            nm(&c.capture), nm(&c.out[0]), nm(&c.out[1]), nm(&c.out[2])
        );
        if !ask("Pakai ini? (Enter = ya, n = pilih manual): ").eq_ignore_ascii_case("n") {
            return Some(c);
        }
    }
    let mut used: Vec<usize> = Vec::new();
    let c = pick("Sumber (CABLE Input): ", list.len(), &used); used.push(c); let m = pick("Speaker laptop: ", list.len(), &used); used.push(m); let s = pick("Speaker surround: ", list.len(), &used); used.push(s); let x = ask("Speaker tambahan (Enter = tanpa): ").parse::<usize>().ok().filter(|&v| v >= 1 && v <= list.len() && !used.contains(&(v - 1))).map(|v| v - 1);
    let mut cfg = Config::new(list[c].id.clone(), [list[m].id.clone(), x.map(|i| list[i].id.clone()).unwrap_or_default(), list[s].id.clone()]);
    cfg.cap_name = list[c].name.clone();
    cfg.out_name = [list[m].name.clone(), x.map(|i| list[i].name.clone()).unwrap_or_default(), list[s].name.clone()];
    Some(cfg)
}

fn pick_output(cfg: &Config) -> usize {
    loop {
        let i = pick("Output (1 utama, 2 tambahan, 3 surround): ", 3, &[]);
        if !cfg.out[i].is_empty() || !cfg.out_name[i].is_empty() {
            return i;
        }
    }
}

fn names_of(en: &Enumerator, cfg: &Config) -> [String; 3] {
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

fn valid(en: &Enumerator, cfg: &Config) -> bool {
    let have = |i: usize| !cfg.out[i].is_empty() || !cfg.out_name[i].is_empty();
    let ok = |id: &str, name: &str| win::resolve_in(en, id, name).is_some() || !name.is_empty();
    ok(&cfg.capture, &cfg.cap_name)
        && have(0)
        && ok(&cfg.out[0], &cfg.out_name[0])
        && (!have(1) || ok(&cfg.out[1], &cfg.out_name[1]))
        && have(2)
        && ok(&cfg.out[2], &cfg.out_name[2])
}

fn refresh(en: &Enumerator, cfg: &mut Config) {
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

fn sync_cfg(cfg: &mut Config, eng: &Engine) {
    for i in 0..3 {
        cfg.trim[i] = eng.sh.trim[i].load(Relaxed); if eng.sh.lo_known[i].load(Relaxed) { cfg.lo[i] = Some(eng.sh.lo[i].load(Relaxed)); }
    }
}

fn trim_loop(eng: &Engine, cfg: &Config, names: &[String; 3]) {
    let mut i = pick_output(cfg);
    let mut solo = false;
    let run = AtomicBool::new(true);
    let sh = &eng.sh;
    eng.solo(None);
    println!("Semua output aktif berbunyi tiap 1 detik; trim yang diedit: output {} ({}).", i + 1, names[i]);
    thread::scope(|sc| {
        sc.spawn(|| {
            let mut n = 0u32;
            while run.load(Relaxed) {
                if n % 20 == 0 {
                    sh.ring.lock().unwrap().arm_click(dsp::tick());
                }
                n += 1;
                sleep(Duration::from_millis(50));
            }
        });
        println!("Bunyi tes berjalan tiap 1 detik.");
        println!("Ketik angka ms (mis. 200), + / - (10 ms), ++ / -- (50 ms), o1 / o2 / o3 ganti output, s = solo output terpilih / semua, Enter selesai.");
        loop {
            let cur = sh.trim[i].load(Relaxed);
            println!("Trim output {} ({}): {:+.1} ms{}", i + 1, names[i], cur as f64 / 1000.0, if solo { " [solo]" } else { "" });
            let s = ask("> ");
            let next = match s.as_str() {
                "" => break,
                "s" => {
                    solo = !solo;
                    eng.solo(if solo { Some(i) } else { None });
                    if solo {
                        println!("Solo: hanya output {} ({}) yang berbunyi.", i + 1, names[i]);
                    } else {
                        println!("Semua output berbunyi lagi.");
                    }
                    continue;
                }
                "o1" => {
                    i = 0;
                    eng.solo(if solo { Some(i) } else { None });
                    println!("Trim sekarang untuk output {} ({}).", i + 1, names[i]);
                    continue;
                }
                "o2" => {
                    if !cfg.out[1].is_empty() {
                        i = 1;
                        eng.solo(if solo { Some(i) } else { None });
                        println!("Trim sekarang untuk output {} ({}).", i + 1, names[i]);
                    } else {
                        println!("Output 2 tidak dipakai.");
                    }
                    continue;
                }
                "o3" => {
                    i = 2;
                    eng.solo(if solo { Some(i) } else { None });
                    println!("Trim sekarang untuk output {} ({}).", i + 1, names[i]);
                    continue;
                }
                "+" => cur + 10_000,
                "-" => cur - 10_000,
                "++" => cur + 50_000,
                "--" => cur - 50_000,
                v => match v.parse::<f64>() {
                    Ok(x) => (x * 1000.0) as i64,
                    Err(_) => {
                        println!("Masukan tidak valid.");
                        continue;
                    }
                },
            };
            eng.set_trim(i, next.clamp(-500_000, 800_000));
        }
        run.store(false, Relaxed);
    });
    eng.solo(None);
}

fn tone_test(eng: &Engine) {
    println!("Memutar 3 bunyi klik. Semua output harus terdengar serempak.");
    for _ in 0..3 {
        eng.click();
        sleep(Duration::from_millis(1200));
    }
}

fn number(p: &str, cur: u32, min: u32, max: u32) -> u32 {
    ask(&format!("{} ({}-{}, sekarang {}, Enter = tetap): ", p, min, max, cur))
        .parse::<u32>()
        .map(|v| v.clamp(min, max))
        .unwrap_or(cur)
}

fn mix_menu(cfg: &mut Config, eng: &Engine) {
    println!("Mode 0: stereo di ketiga output");
    println!("Mode 1: stereo, output 3 = bass + side");
    println!("Mode 2: 5.1 (output 1 = depan kiri/kanan, output 2 = center, output 3 = surround + LFE + bass)");
    cfg.mode = number("Mode", cfg.mode as u32, 0, 2) as u8;
    if cfg.mode != 0 {
        cfg.cutoff = number("Batas bass Hz", cfg.cutoff, 60, 400);
        cfg.side = number("Volume side/surround %", cfg.side, 0, 300);
        cfg.bass = number("Volume bass %", cfg.bass, 0, 300);
    }
    eng.set_mix(cfg);
    match cfg.save() {
        Ok(_) => println!("Tersimpan."),
        Err(e) => println!("{}", e),
    }
}

fn verb_menu(cfg: &mut Config, eng: &Engine) {
    println!("Efek reverb stadion: gema panjang, paling terasa di speaker tambahan/surround.");
    println!("0 = mati. Sekitar 25-45% sudah terasa seperti stadion/gedung besar.");
    cfg.verb = number("Jumlah reverb %", cfg.verb, 0, 100);
    if cfg.verb > 0 {
        cfg.vsize = number("Ukuran ruang / panjang gema %", cfg.vsize, 0, 100);
        cfg.vdamp = number("Redam gema (makin besar = makin tenggelam) %", cfg.vdamp, 0, 100);
        cfg.vpre = number("Jeda awal gema (predelay) ms", cfg.vpre, 0, 150);
    }
    eng.set_mix(cfg);
    match cfg.save() {
        Ok(_) => println!("Tersimpan."),
        Err(e) => println!("{}", e),
    }
}

fn menu() {
    println!();
    println!("1. Status");
    println!("2. Kalibrasi otomatis semua output (mikrofon)");
    println!("3. Kalibrasi otomatis satu output");
    println!("4. Bunyi tes");
    println!("5. Kalibrasi manual (trim ms)");
    println!("6. Reset trim");
    println!("7. Simpan konfigurasi");
    println!("8. Pilih ulang perangkat");
    println!("9. Mode campuran (stereo / surround / 5.1)");
    println!("10. Master volume");
    println!("11. Efek reverb stadion");
    println!("0. Keluar");
}

fn main() {
    win::set_utf8(); if let Ok(n) = std::fs::read_to_string(std::env::current_exe().unwrap_or_default().with_file_name("master.txt")).unwrap_or_default().trim().parse::<u32>() { dsp::MASTER.store(n.min(100), Relaxed); }
    win::com_init();
    win::timer_begin();
    let en = match Enumerator::new() {
        Ok(e) => e,
        Err(e) => {
            println!("{}", e);
            return;
        }
    };
    let list = match en.list(0) {
        Ok(l) => l,
        Err(e) => {
            println!("{}", e);
            return;
        }
    };
    let mut cfg = match Config::load() {
        Some(c) if valid(&en, &c) => {
            let a = ask("Pakai konfigurasi tersimpan? (y/n): ");
            if a.eq_ignore_ascii_case("y") {
                c
            } else {
                match setup(&list) {
                    Some(c) => c,
                    None => return,
                }
            }
        }
        _ => match setup(&list) {
            Some(c) => c,
            None => return,
        },
    };
    refresh(&en, &mut cfg);
    let _ = cfg.save();
    let mut names = names_of(&en, &cfg);
    println!();
    let mut default_ok = false;
    if cfg.autodef != 0 {
        if let Some(prev) = win::capture_to_default(&cfg.capture, &cfg.cap_name) {
            println!(
                "Default output Windows otomatis dipindah ke {} (sebelumnya {}); akan dikembalikan saat aplikasi keluar.",
                cfg.cap_name, prev
            );
            default_ok = true;
        } else {
            let cur = en.default_device(0).ok().and_then(|d| d.id().ok());
            default_ok = cur.as_deref().map(|c| c.eq_ignore_ascii_case(&cfg.capture)).unwrap_or(false);
        }
    }
    if !default_ok {
        println!("Pastikan perangkat sumber menjadi Default output di pengaturan suara Windows.");
    }
    if cfg.autodef != 0 && win::ensure_input_volume(&cfg.capture) {
        println!("Volume input {} tadinya 0%/mute; disetel ke 100%. Atur master pakai tombol volume Windows (F2/F3).", cfg.cap_name);
    }
    println!("Perangkat sumber itu sebaiknya tidak menghasilkan suara sendiri (kabel virtual atau monitor tanpa speaker).");
    let mut eng = Some(Engine::start(&cfg));
    loop {
        menu();
        let c = ask("Pilih: ");
        match c.as_str() {
            "1" => {
                if let Some(e) = eng.as_ref() {
                    println!("{}", e.status(&names));
                }
            }
            "2" | "3" => {
                let only = if c == "3" { Some(pick_output(&cfg)) } else { None };
                if let Some(e) = eng.take() {
                    sync_cfg(&mut cfg, &e);
                    e.stop();
                }
                calib::run(&mut cfg, &names, only);
                let _ = cfg.save();
                eng = Some(Engine::start(&cfg));
            }
            "4" => {
                if let Some(e) = eng.as_ref() {
                    tone_test(e);
                }
            }
            "5" => {
                if let Some(e) = eng.as_ref() {
                    trim_loop(e, &cfg, &names);
                }
            }
            "6" => {
                if let Some(e) = eng.as_ref() {
                    for i in 0..3 {
                        e.set_trim(i, 0);
                    }
                }
            }
            "7" => {
                if let Some(e) = eng.as_ref() {
                    sync_cfg(&mut cfg, e);
                }
                match cfg.save() {
                    Ok(_) => println!("Tersimpan."),
                    Err(e) => println!("{}", e),
                }
            }
            "8" => {
                if let Some(e) = eng.take() {
                    e.stop();
                }
                let list = en.list(0).unwrap_or_default();
                match setup(&list) {
                    Some(mut c) => {
                        refresh(&en, &mut c);
                        if let Some(name) = win::restore_default(&cfg.capture) {
                            println!("Default output Windows dikembalikan ke {}.", name);
                        }
                        cfg = c;
                        names = names_of(&en, &cfg);
                        if cfg.autodef != 0 {
                            if let Some(prev) = win::capture_to_default(&cfg.capture, &cfg.cap_name) {
                                println!(
                                    "Default output Windows otomatis dipindah ke {} (sebelumnya {}).",
                                    cfg.cap_name, prev
                                );
                            }
                            if win::ensure_input_volume(&cfg.capture) {
                                println!("Volume input {} tadinya 0%/mute; disetel ke 100%.", cfg.cap_name);
                            }
                        }
                        let _ = cfg.save();
                    }
                    None => {}
                }
                eng = Some(Engine::start(&cfg));
            }
            "9" => {
                if let Some(e) = eng.as_ref() {
                    sync_cfg(&mut cfg, e);
                    mix_menu(&mut cfg, e);
                }
            }
            "10" => { let v = number("Master volume %", dsp::MASTER.load(Relaxed), 0, 100); dsp::MASTER.store(v, Relaxed); if std::fs::write(std::env::current_exe().unwrap_or_default().with_file_name("master.txt"), v.to_string()).is_err() { println!("Gagal menyimpan."); } } "11" => {
                if let Some(e) = eng.as_ref() {
                    sync_cfg(&mut cfg, e);
                    verb_menu(&mut cfg, e);
                }
            } "0" => break,
            _ => println!("Pilihan tidak valid."),
        }
    }
    if let Some(e) = eng.take() {
        sync_cfg(&mut cfg, &e);
        e.stop();
    }
    if let Some(name) = win::restore_default(&cfg.capture) {
        println!("Default output Windows dikembalikan ke {}.", name);
    }
    refresh(&en, &mut cfg);
    let _ = cfg.save();
    win::timer_end();
    win::com_uninit();
}
