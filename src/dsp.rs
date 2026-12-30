use crate::win::Fmt;
use std::f64::consts::PI;

pub const RATE: u32 = 48000;
pub const RING_FRAMES: usize = 48000 * 8;

pub type Frame = [f32; 6];

pub const STEREO: u8 = 0;
pub const SIDE: u8 = 1;
pub const FIVE_ONE: u8 = 2;

pub static MASTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
pub static INPUT_GAIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);

const LIM_D: usize = 144;
const LIM_CEIL: f32 = 0.975;

pub const VERB_PRE: usize = RATE as usize * 150 / 1000;
const VERB_GAIN: f32 = 14.0;

struct Bank {
    comb: [Vec<f32>; 8],
    ci: [usize; 8],
    filt: [f32; 8],
    ap: [Vec<f32>; 4],
    ai: [usize; 4],
}

impl Bank {
    fn new() -> Bank {
        const COMB: [usize; 8] = [1215, 1293, 1390, 1476, 1548, 1623, 1695, 1760];
        const AP: [usize; 4] = [605, 480, 371, 245];
        const SPREAD: usize = 25;
        Bank {
            comb: std::array::from_fn(|i| vec![0.0; COMB[i] + SPREAD]),
            ci: [0; 8],
            filt: [0.0; 8],
            ap: std::array::from_fn(|i| vec![0.0; AP[i] + SPREAD]),
            ai: [0; 4],
        }
    }

    fn step(&mut self, x: f32, fb: f32, d1: f32) -> f32 {
        let d2 = 1.0 - d1;
        let mut y = 0.0;
        for k in 0..8 {
            let i = self.ci[k];
            let o = self.comb[k][i];
            let f = o * d2 + self.filt[k] * d1;
            self.filt[k] = f;
            self.comb[k][i] = x + f * fb;
            self.ci[k] = if i + 1 == self.comb[k].len() { 0 } else { i + 1 };
            y += o;
        }
        y *= 0.125;
        for k in 0..4 {
            let i = self.ai[k];
            let buf = self.ap[k][i];
            self.ap[k][i] = y + buf * 0.5;
            self.ai[k] = if i + 1 == self.ap[k].len() { 0 } else { i + 1 };
            y = buf - y;
        }
        y
    }
}

pub struct Reverb {
    l: Bank,
    r: Bank,
    pre: Vec<[f32; 2]>,
    pi: usize,
    fb: f32,
    d1: f32,
    delay: usize,
    gain: f32,
}

impl Reverb {
    pub fn new() -> Reverb {
        Reverb {
            l: Bank::new(),
            r: Bank::new(),
            pre: vec![[0.0; 2]; VERB_PRE],
            pi: 0,
            fb: 0.7,
            d1: 0.12,
            delay: 0,
            gain: 0.0,
        }
    }

    pub fn set(&mut self, wet: f32, size: f32, damp: f32, pre_ms: u32) {
        self.gain = wet * VERB_GAIN;
        let room = 0.55 + 0.44 * size;
        self.fb = 0.7 + 0.28 * room;
        self.d1 = damp * 0.4;
        self.delay = (pre_ms as usize * RATE as usize / 1000).min(VERB_PRE - 1);
    }

    pub fn step(&mut self, l: f32, r: f32) -> [f32; 2] {
        self.pre[self.pi] = [l, r];
        let d = self.pre[(self.pi + VERB_PRE - self.delay) % VERB_PRE];
        self.pi = if self.pi + 1 == VERB_PRE { 0 } else { self.pi + 1 };
        [
            self.l.step(d[0] * 0.015, self.fb, self.d1) * self.gain,
            self.r.step(d[1] * 0.015, self.fb, self.d1) * self.gain,
        ]
    }
}
pub struct Ring {
    buf: Vec<[[f32; 2]; 3]>,
    pub head: u64,
    click: Vec<f32>,
    click_pos: usize, center: bool,
    mode: u8,
    b: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
    surround: f32,
    bass: f32,
    verb: Reverb,
    wet: f32,
    hpl: f32,
    hpr: f32,
    lim_dly: Vec<[[f32; 2]; 3]>,
    lim_a: Vec<f32>,
    lim_g: Vec<f32>,
    lim_env: f32,
    lim_pos: usize,
    lim_apos: usize,
}

impl Ring {
    pub fn new() -> Ring {
        Ring {
            buf: vec![[[0.0; 2]; 3]; RING_FRAMES],
            head: 0,
            click: Vec::new(),
            click_pos: 0,
            mode: STEREO, center: true,
            b: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
            surround: 1.0,
            bass: 1.0,
            verb: Reverb::new(),
            wet: 0.0,
            hpl: 0.0,
            hpr: 0.0,
            lim_dly: vec![[[0.0; 2]; 3]; LIM_D],
            lim_a: vec![1.0; LIM_D + 1],
            lim_g: vec![1.0; LIM_D],
            lim_env: 1.0,
            lim_pos: 0,
            lim_apos: 0,
        }
    }

    pub fn set_mix(&mut self, mode: u8, center: bool, cutoff: f64, surround: f32, bass: f32) {
        let w = 2.0 * PI * cutoff / RATE as f64;
        let alpha = w.sin() / std::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        self.mode = mode; self.center = center;
        self.b = ((1.0 - w.cos()) / 2.0 / a0) as f32;
        self.a1 = (-2.0 * w.cos() / a0) as f32;
        self.a2 = ((1.0 - alpha) / a0) as f32;
        self.surround = surround;
        self.bass = bass;
    }

    pub fn set_verb(&mut self, wet: f32, size: f32, damp: f32, pre_ms: u32) {
        self.wet = wet.max(0.0);
        self.verb.set(wet, size, damp, pre_ms);
    }

    pub fn wet(&self) -> f32 {
        self.wet
    }

    fn low(&mut self, x: f32) -> f32 {
        let y = self.b * x + self.z1;
        self.z1 = 2.0 * self.b * x - self.a1 * y + self.z2;
        self.z2 = self.b * x - self.a2 * y;
        y
    }

    pub fn arm_click(&mut self, c: Vec<f32>) {
        self.click = c;
        self.click_pos = 0;
    }

    pub fn push(&mut self, frames: &[Frame]) {
        const K: f32 = 0.707;
        let cap = self.buf.len() as u64;
        for f in frames {
            let [fl, fr, c, lfe, sl, sr] = *f;
            let l = fl + K * c + K * sl;
            let r = fr + K * c + K * sr;
            let mut bus = [[l, r]; 3];
            if self.mode == SIDE {
                let v = self.low((l + r) * 0.5) * self.bass + (l - r) * 0.5 * self.surround;
                bus[2] = [v, v];
            } else if self.mode == FIVE_ONE {
                let low = (self.low((fl + fr + c + sl + sr) * 0.5) + lfe) * self.bass;
                bus = [
                    if self.center { [fl, fr] } else { [fl + K * c, fr + K * c] },
                    [c, c],
                    [sl * self.surround + low, sr * self.surround + low],
                ];
            }
            let g = MASTER.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.0
                * INPUT_GAIN.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
            let dg = g / (1.0 + 0.55 * self.wet);
            for o in bus.iter_mut() { o[0] *= dg; o[1] *= dg; }
            if self.wet > 0.0 {
                let sl = l * dg; let sr = r * dg;
                self.hpl += 0.0156 * (sl - self.hpl); let send_l = sl - self.hpl;
                self.hpr += 0.0156 * (sr - self.hpr); let send_r = sr - self.hpr;
                let [wl, wr] = self.verb.step(send_l, send_r);
                let m = (wl + wr) * 0.5;
                match self.mode {
                    SIDE => {
                        bus[0][0] += wl * 0.7; bus[0][1] += wr * 0.7;
                        bus[1][0] += wl * 0.7; bus[1][1] += wr * 0.7;
                        bus[2][0] += wl; bus[2][1] += wr;
                    }
                    FIVE_ONE => {
                        bus[0][0] += wl * 0.8; bus[0][1] += wr * 0.8;
                        bus[1][0] += m * 0.4; bus[1][1] += m * 0.4;
                        bus[2][0] += wl; bus[2][1] += wr;
                    }
                    _ => for o in bus.iter_mut() { o[0] += wl; o[1] += wr; },
                }
            }
            if self.click_pos < self.click.len() {
                let k = self.click[self.click_pos];
                for o in bus.iter_mut() {
                    o[0] += k;
                    o[1] += k;
                }
                self.click_pos += 1;
            }
            let mut pk = 0.0f32;
            for o in bus.iter() {
                pk = pk.max(o[0].abs()).max(o[1].abs());
            }
            let d = if pk > LIM_CEIL { LIM_CEIL / pk } else { 1.0 };
            let rel = 1.0 / (RATE as f32 * 0.08);
            let mut a = (self.lim_env + rel).min(1.0);
            if d < a {
                a = d;
            }
            self.lim_env = a;
            self.lim_a[self.lim_apos] = a;
            self.lim_apos = if self.lim_apos + 1 == LIM_D + 1 { 0 } else { self.lim_apos + 1 };
            let mut m = 1.0f32;
            for &v in self.lim_a.iter() {
                if v < m {
                    m = v;
                }
            }
            self.lim_g[self.lim_pos] = m;
            let mut sum = 0.0f32;
            for &v in self.lim_g.iter() {
                sum += v;
            }
            let gain = (sum / LIM_D as f32).max(0.0);
            let mut out = self.lim_dly[self.lim_pos];
            self.lim_dly[self.lim_pos] = bus;
            self.lim_pos = if self.lim_pos + 1 == LIM_D { 0 } else { self.lim_pos + 1 };
            for o in out.iter_mut() {
                o[0] *= gain;
                o[1] *= gain;
            }
            self.buf[(self.head % cap) as usize] = out;
            self.head += 1;
        }
    }

    pub fn oldest(&self) -> u64 {
        self.head.saturating_sub(self.buf.len() as u64 - 2)
    }

    pub fn at(&self, pos: f64, output: usize) -> [f32; 2] {
        let cap = self.buf.len() as u64;
        let whole = pos.floor();
        let fr = (pos - whole) as f32;
        let i = whole as u64;
        let a = self.buf[(i % cap) as usize][output];
        let b = self.buf[((i + 1) % cap) as usize][output];
        [
            (a[0] + (b[0] - a[0]) * fr).clamp(-1.0, 1.0),
            (a[1] + (b[1] - a[1]) * fr).clamp(-1.0, 1.0),
        ]
    }
}

pub struct Resampler {
    step: f64,
    pos: f64,
    q: Vec<Frame>,
}

impl Resampler {
    pub fn new(in_rate: u32) -> Resampler {
        Resampler {
            step: in_rate as f64 / RATE as f64,
            pos: 0.0,
            q: Vec::new(),
        }
    }

    pub fn process(&mut self, input: &[Frame], out: &mut Vec<Frame>) {
        self.q.extend_from_slice(input);
        while self.pos + 1.0 < self.q.len() as f64 {
            let i = self.pos as usize;
            let fr = (self.pos - i as f64) as f32;
            let a = self.q[i];
            let b = self.q[i + 1];
            out.push(std::array::from_fn(|c| a[c] + (b[c] - a[c]) * fr));
            self.pos += self.step;
        }
        let drop = self.pos as usize;
        if drop > 0 {
            self.q.drain(..drop);
            self.pos -= drop as f64;
        }
    }
}

fn sample(d: &[u8], bits: usize, float: bool) -> f32 {
    match (bits, float) {
        (32, true) => f32::from_le_bytes([d[0], d[1], d[2], d[3]]),
        (32, false) => i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as f32 / 2147483648.0,
        (16, _) => i16::from_le_bytes([d[0], d[1]]) as f32 / 32768.0,
        (24, _) => {
            let v = (((d[0] as i32) << 8) | ((d[1] as i32) << 16) | ((d[2] as i32) << 24)) >> 8;
            v as f32 / 8388608.0
        }
        _ => 0.0,
    }
}

fn layout(t: &[f32; 8], m: usize) -> Frame {
    match m {
        1 => [t[0], t[0], 0.0, 0.0, 0.0, 0.0],
        2 | 3 => [t[0], t[1], 0.0, 0.0, 0.0, 0.0],
        4 | 5 => [t[0], t[1], 0.0, 0.0, t[2], t[3]],
        6 | 7 => [t[0], t[1], t[2], t[3], t[4], t[5]],
        _ => [t[0], t[1], t[2], t[3], t[4] + t[6], t[5] + t[7]],
    }
}

pub fn decode(data: &[u8], frames: usize, f: &Fmt, silent: bool, out: &mut Vec<Frame>) {
    if silent || data.len() < frames * f.block {
        out.extend(std::iter::repeat([0.0f32; 6]).take(frames));
        return;
    }
    let bps = f.bits / 8;
    let ch = f.ch.max(1);
    let m = ch.min(8);
    let mut tmp = [0f32; 8];
    for n in 0..frames {
        let base = n * f.block;
        for c in 0..m {
            tmp[c] = sample(&data[base + c * bps..], f.bits, f.float);
        }
        out.push(layout(&tmp, m));
    }
}

pub fn chirp() -> Vec<f32> {
    let n = 4800usize;
    let f0 = 1500.0f64;
    let f1 = 5000.0f64;
    let t = n as f64 / RATE as f64;
    (0..n)
        .map(|i| {
            let x = i as f64 / RATE as f64;
            let ph = 2.0 * PI * (f0 * x + (f1 - f0) / (2.0 * t) * x * x);
            let edge = i.min(n - 1 - i) as f64 / 240.0;
            let w = edge.min(1.0);
            (0.3 * w * ph.sin()) as f32
        })
        .collect()
}

pub fn tick() -> Vec<f32> {
    chirp().iter().map(|v| v * 2.6).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    let n = a.len() / 8 * 8;
    let mut i = 0;
    while i < n {
        for l in 0..8 {
            acc[l] += a[i + l] * b[i + l];
        }
        i += 8;
    }
    let mut s: f32 = acc.iter().sum();
    while i < a.len() {
        s += a[i] * b[i];
        i += 1;
    }
    s
}

pub fn locate(x: &[f32], t: &[f32]) -> Option<usize> {
    if x.len() <= t.len() {
        return None;
    }
    let n = x.len() - t.len();
    let mut best = 0f32;
    let mut bi = 0usize;
    let mut sum = 0f64;
    for k in 0..n {
        let c = dot(&x[k..k + t.len()], t).abs();
        sum += c as f64;
        if c > best {
            best = c;
            bi = k;
        }
    }
    let mean = (sum / n as f64) as f32;
    if best > mean * 8.0 && best > 0.5 {
        Some(bi)
    } else {
        None
    }
}
