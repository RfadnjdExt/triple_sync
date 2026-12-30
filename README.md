# triple_sync

Router audio Windows berbasis WASAPI loopback: menangkap suara sistem dari kabel virtual
VB-Audio Virtual Cable (`CABLE Input`), memprosesnya, lalu memutar ke beberapa output fisik
sekaligus dengan latensi yang diselaraskan.

Dirancang untuk laptop dengan speaker internal (Realtek), speaker Bluetooth, dan output
tambahan (mis. output surround/bass) yang harus berbunyi serempak.

## Fitur

- **Multi-output tersinkron** — sampai 3 output (utama, tambahan, surround) dengan buffer
  bersama dan kompensasi latensi per output (`lo0`, `lo1`, `lo2`) plus trim manual.
- **Mode campuran** — `0` stereo di semua output, `1` stereo dengan output 3 berisi bass + side,
  `2` 5.1 (depan, center, surround + LFE + bass).
- **Reverb stadion** opsional dan **limiter look-ahead** 3 ms (ceiling 0.975) supaya tidak
  clipping saat volume tinggi.
- **Auto default output** — saat aplikasi dijalankan, default output Windows dipindah ke
  `CABLE Input` agar suara sistem otomatis masuk; dikembalikan saat aplikasi keluar
  (termasuk Ctrl+C / jendela ditutup). Bisa dimatikan lewat `autodef=0`.
- **Master volume dari volume input** — volume dan mute endpoint input dibaca tiap ±100 ms
  lalu dipakai sebagai master volume. Karena default output = `CABLE Input`, tombol volume
  keyboard (mis. F2/F3) atau slider Windows langsung mengatur kekuatan output. Kalau saat start
  volume input 0%/mute, aplikasi menyetelnya ke 100% dan unmute.
- **Volume output otomatis 40%** setiap kali output tersambung (`vol=40`).
- **Deteksi perangkat berdasarkan nama** — ID dan nama endpoint disimpan; kalau perangkat
  Bluetooth tersambung ulang dengan ID baru (`Headphones (13- CA-6928V1.6)`), aplikasi tetap
  menemukannya lewat nama yang dinormalisasi.
- **Auto-pair Bluetooth** — kalau output Bluetooth terkonfigurasi hilang, aplikasi:
  1. mengaktifkan layanan audio A2DP/AVRCP perangkat yang sudah tersambung tapi endpoint
     audionya belum muncul,
  2. memindai perangkat baru dalam mode pairing lalu memasangkannya otomatis,
  3. menghapus pairing/riwayat lama bernama sama yang tidak sedang tersambung (duplikat
     yang menumpuk), tanpa menyentuh perangkat yang aktif.
- **Auto-kalibrasi** output 3 secara berkala (tiap 5 menit) memakai mikrofon.

## Kebutuhan

- Windows 10/11 (x64), Rust toolchain MSVC dan Windows SDK (`bthprops.lib`, `ole32`, `avrt`).
- VB-Audio Virtual Cable terpasang (untuk `CABLE Input`).
- Mikrofon untuk kalibrasi otomatis.

## Build

```powershell
cargo build --release
```

Hasil: `target\release\triple_sync.exe`.

## Menjalankan

Jalankan `target\release\triple_sync.exe` (double-click atau dari terminal). File berikut harus
berada satu folder dengan exe:

- `triple_sync.exe`
- `triple_sync.cfg` (dibuat otomatis kalau belum ada lewat menu setup)
- `master.txt` (opsional, default 100)

Alur singkat:

1. Jawab `y` pada `Pakai konfigurasi tersimpan? (y/n):` untuk memakai konfigurasi tersimpan.
2. Aplikasi memindahkan default output Windows ke `CABLE Input`, menyalakan output, dan
   menyetel volume output ke 40%.
3. Putar audio dari aplikasi apa pun; suara keluar ke semua output yang aktif.
4. Atur keras-pelannya dengan tombol volume Windows / keyboard.
5. Pilih `0` untuk keluar (default output dipulihkan).

Saat pertama kali dijalankan tanpa config valid, aplikasi mendeteksi otomatis peran perangkat
(sumber `CABLE Input`, speaker utama Realtek, surround Bluetooth/headphone) dan meminta
konfirmasi sebelum memakai hasil deteksi.

## Menu

| No | Menu |
|----|------|
| 1 | Status (sumber, output, latensi, antrean, master volume, reverb, log auto-pair) |
| 2 | Kalibrasi otomatis semua output (mikrofon) |
| 3 | Kalibrasi otomatis satu output |
| 4 | Bunyi tes (3 klik di semua output) |
| 5 | Kalibrasi manual (trim ms per output, solo) |
| 6 | Reset trim |
| 7 | Simpan konfigurasi |
| 8 | Pilih ulang perangkat |
| 9 | Mode campuran (stereo / bass+side / 5.1) |
| 10 | Master volume aplikasi (0–100, disimpan ke `master.txt`) |
| 11 | Efek reverb stadion |
| 0 | Keluar |

## Konfigurasi (`triple_sync.cfg`)

| Key | Keterangan |
|-----|------------|
| `capture`, `capname` | ID dan nama endpoint sumber loopback (`CABLE Input`) |
| `out0`..`out2`, `out0name`..`out2name` | ID dan nama endpoint output (utama, tambahan, surround); `out1` kosong = tidak dipakai |
| `lo0`..`lo2` | Latensi terukur per output (mikro-detik) |
| `trim0`..`trim2` | Trim manual per output (mikro-detik) |
| `mode` | `0` stereo, `1` bass+side di output 3, `2` 5.1 |
| `cutoff`, `side`, `bass` | Frekuensi batas bass (60–400 Hz), volume side/surround (0–300%), volume bass (0–300%) |
| `verb`, `vsize`, `vdamp`, `vpre` | Level reverb (0–100%), ukuran ruang, redaman, predelay (ms) |
| `vol` | Volume endpoint output yang disetel otomatis saat tersambung (0–100%) |
| `autodef` | `1` = default output Windows dipindah otomatis ke `CABLE Input` saat jalan; `0` = tidak |

## Cara kerja singkat

- **Capture** — thread capture membuka endpoint sumber dengan flag loopback WASAPI, men-decode
  audio ke format internal 48 kHz, dan mendorong frame ke ring buffer bersama. Kalau tidak ada
  paket masuk, thread mengisi kekosongan dengan hening berdasarkan jam agar output tidak
  berhenti.
- **Render** — tiap output punya thread sendiri yang me-resolve perangkat (ID lalu nama) dan
  memompa frame dari ring buffer dengan target antrean `BASE_US` (80 ms) + selisih latensi
  output + trim, plus koreksi drift halus.
- **DSP** — `src/dsp.rs`: filter low-pass untuk bass, pemisahan side/surround, reverb, dan
  limiter look-ahead yang diterapkan sama ke semua bus. Master gain = `master.txt` × volume
  input.
- **Pairing** — `src/bt.rs` memakai API Bluetooth klasik (`bthprops`): inquiry, autentikasi
  tanpa PIN, dan pengaktifan layanan audio.

## Catatan

- Auto-pair hanya bekerja selama `triple_sync` berjalan dan perangkat Bluetooth berada dalam
  mode pairing/discoverable.
- Kalau audio terasa tidak sinkron setelah perangkat Bluetooth tersambung ulang, jalankan
  kalibrasi ulang (menu 3 untuk satu output atau menu 2 untuk semua).
- `triple_sync.cfg` dan `master.txt` tidak di-commit di repo ini karena berisi ID perangkat dan
  pengaturan lokal.
