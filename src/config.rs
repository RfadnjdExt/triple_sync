use std::fs;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Config {
    pub capture: String,
    pub cap_name: String,
    pub out: [String; 3],
    pub out_name: [String; 3],
    pub lo: [Option<i64>; 3],
    pub trim: [i64; 3],
    pub mode: u8,
    pub cutoff: u32,
    pub side: u32,
    pub bass: u32,
    pub verb: u32,
    pub vsize: u32,
    pub vdamp: u32,
    pub vpre: u32,
    pub vol: u32,
    pub autodef: u32,
}

fn path() -> PathBuf {
    match std::env::current_exe() {
        Ok(p) => p.with_file_name("triple_sync.cfg"),
        Err(_) => PathBuf::from("triple_sync.cfg"),
    }
}

impl Config {
    pub fn new(capture: String, out: [String; 3]) -> Config {
        Config {
            capture,
            cap_name: String::new(),
            out,
            out_name: [String::new(), String::new(), String::new()],
            lo: [None; 3],
            trim: [0; 3],
            mode: 1,
            cutoff: 150,
            side: 150,
            bass: 100,
            verb: 40,
            vsize: 80,
            vdamp: 30,
            vpre: 40,
            vol: 40,
            autodef: 1,
        }
    }

    pub fn load() -> Option<Config> {
        let t = fs::read_to_string(path()).ok()?;
        let mut c = Config::new(String::new(), [String::new(), String::new(), String::new()]);
        for line in t.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim();
                match k.trim() {
                    "capture" => c.capture = v.to_string(),
                    "capname" => c.cap_name = v.to_string(),
                    "out0" => c.out[0] = v.to_string(),
                    "out1" => c.out[1] = v.to_string(),
                    "out2" => c.out[2] = v.to_string(),
                    "out0name" => c.out_name[0] = v.to_string(),
                    "out1name" => c.out_name[1] = v.to_string(),
                    "out2name" => c.out_name[2] = v.to_string(),
                    "lo0" => c.lo[0] = v.parse().ok(),
                    "lo1" => c.lo[1] = v.parse().ok(),
                    "lo2" => c.lo[2] = v.parse().ok(),
                    "trim0" => c.trim[0] = v.parse().unwrap_or(0),
                    "trim1" => c.trim[1] = v.parse().unwrap_or(0),
                    "trim2" => c.trim[2] = v.parse().unwrap_or(0),
                    "mode" => c.mode = v.parse().unwrap_or(1).min(2),
                    "bass" => c.bass = v.parse().unwrap_or(100).min(300),
                    "cutoff" => c.cutoff = v.parse().unwrap_or(150).clamp(60, 400),
                    "side" => c.side = v.parse().unwrap_or(150).min(300),
                    "verb" => c.verb = v.parse().unwrap_or(40).min(100),
                    "vsize" => c.vsize = v.parse().unwrap_or(80).min(100),
                    "vdamp" => c.vdamp = v.parse().unwrap_or(30).min(100),
                    "vpre" => c.vpre = v.parse().unwrap_or(40).min(150),
                    "vol" => c.vol = v.parse().unwrap_or(40).min(100),
                    "autodef" => c.autodef = if v == "0" { 0 } else { 1 },
                    _ => {}
                }
            }
        }
        if (c.capture.is_empty() && c.cap_name.is_empty())
            || (c.out[0].is_empty() && c.out_name[0].is_empty())
            || (c.out[2].is_empty() && c.out_name[2].is_empty())
        {
            None
        } else {
            Some(c)
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let mut s = String::new();
        s.push_str(&format!("capture={}\n", self.capture));
        s.push_str(&format!("capname={}\n", self.cap_name));
        for i in 0..3 {
            s.push_str(&format!("out{}={}\n", i, self.out[i]));
            s.push_str(&format!("out{}name={}\n", i, self.out_name[i]));
            match self.lo[i] {
                Some(v) => s.push_str(&format!("lo{}={}\n", i, v)),
                None => s.push_str(&format!("lo{}=\n", i)),
            }
            s.push_str(&format!("trim{}={}\n", i, self.trim[i]));
        }
        s.push_str(&format!("mode={}\n", self.mode));
        s.push_str(&format!("bass={}\n", self.bass));
        s.push_str(&format!("cutoff={}\n", self.cutoff));
        s.push_str(&format!("side={}\n", self.side));
        s.push_str(&format!("verb={}\n", self.verb));
        s.push_str(&format!("vsize={}\n", self.vsize));
        s.push_str(&format!("vdamp={}\n", self.vdamp));
        s.push_str(&format!("vpre={}\n", self.vpre));
        s.push_str(&format!("vol={}\n", self.vol));
        s.push_str(&format!("autodef={}\n", if self.autodef == 0 { 0 } else { 1 }));
        fs::write(path(), s).map_err(|e| format!("gagal menyimpan konfigurasi: {}", e))
    }
}
