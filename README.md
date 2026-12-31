# triple_sync

Router audio Windows berbasis WASAPI loopback: menangkap suara sistem dari kabel virtual
VB-Audio Virtual Cable (`CABLE Input`), memprosesnya, lalu memutar ke beberapa output fisik
sekaligus dengan latensi yang diselaraskan. Antarmuka berupa aplikasi desktop GUI.

Dirancang untuk laptop dengan speaker internal (Realtek), speaker Bluetooth, dan output
tambahan (mis. output surround/bass) yang harus berbunyi serempak.

## Fitur

- **GUI desktop**: status langsung, kalibrasi, trim manual, mode campuran, master volume,
  reverb, dan pemilihan perangkat dalam satu jendela.
- **Multi-output tersinkron**: sampai 3 output (utama, tambahan, surround) dengan buffer
  bersama dan kompensasi latensi per output (`lo0`, `lo1`, `lo2`) plus trim manual.
- **Mode campuran**: `0` stereo di semua output, `1` stereo dengan output 3 berisi bass + side,
  `2` 5.1 (depan, center, surround + LFE + bass).
- **Reverb stadion** opsional dan **limiter look-ahead** 3 ms (ceiling 0.975) supaya tidak
  clipping saat volume tinggi.
- **Auto default output**: saat aplikasi dijalankan, default output Windows dipindah ke
  `CABLE Input` agar suara sistem otomatis masuk; dikembalikan saat aplikasi keluar
  (termasuk tombol Keluar, tombol X jendela, atau Ctrl+C). Bisa dimatikan lewat `autodef=0`
  di berkas konfigurasi.
- **Master volume dari volume input**: volume dan mute endpoint input dibaca tiap ±100 ms
  lalu dipakai sebagai master volume. Karena default output = `CABLE Input`, tombol volume
  keyboard (mis. F2/F3) atau slider Windows langsung mengatur kekuatan output. Kalau saat start
  volume input 0%/mute, aplikasi menyetelnya ke 100% dan unmute.
- **Volume output otomatis 40%** setiap kali output tersambung (`vol=40`).
- **Deteksi perangkat berdasarkan nama**: ID dan nama endpoint disimpan; kalau perangkat
  Bluetooth tersambung ulang dengan ID baru (`Headphones (13- CA-6928V1.6)`), aplikasi tetap
  menemukannya lewat nama yang dinormalisasi.
- **Auto-pair Bluetooth**: kalau output Bluetooth terkonfigurasi hilang, aplikasi:
  1. mengaktifkan layanan audio A2DP/AVRCP perangkat yang sudah tersambung tapi endpoint
     audionya belum muncul,
  2. memasangkan perangkat lewat jalur Windows (WinRT `DeviceInformation.Pairing`, tanpa
     dialog) lalu memindai perangkat baru sebagai cadangan,
  3. hanya menghapus riwayat lama bernama sama yang tidak sedang tersambung, tanpa
     menyentuh perangkat yang aktif maupun pairing yang sedang dipakai.
- **Auto-kalibrasi** output 3 secara berkala (selang acak 5-15 menit) memakai mikrofon.
- **Log**: aktivitas penting ditulis ke berkas `triple_sync.log` dan panel LOG di jendela.

## Teknologi

- Rust 2024 (MSVC, x86_64)
- GPUI 0.3 (render Direct3D 11 lewat `gpui_renderer_d3d11`) sebagai GUI desktop
- tokio sebagai runtime untuk tugas latar (kalibrasi, bunyi tes, timer trim)
- crate `windows` 0.62 untuk WASAPI, COM, dan Bluetooth
- serde + serde_json untuk konfigurasi
- tracing + tracing-subscriber + tracing-appender untuk log berkas

## Kebutuhan

- Windows 10/11 (x64), Rust toolchain MSVC dan Windows SDK.
- VB-Audio Virtual Cable terpasang (untuk `CABLE Input`).
- Mikrofon untuk kalibrasi otomatis.
- GPU yang mendukung Direct3D 11 untuk merender jendela GPUI.

## Build

```powershell
cargo build --release
```

Hasil: `target\release\triple_sync.exe`.

## Menjalankan

Jalankan `target\release\triple_sync.exe` (double-click atau dari terminal). File berikut
berada satu folder dengan exe:

- `triple_sync.exe`
- `triple_sync.json` (dibuat otomatis; kalau belum ada, nilai dari `triple_sync.cfg` lama
  dibaca lalu dimigrasikan ke JSON)
- `master.txt` (opsional, default 100)
- `triple_sync.log` (dibuat otomatis oleh tracing)

Alur singkat:

1. Kalau konfigurasi tersimpan ada dan perangkatnya ditemukan, aplikasi langsung memakainya.
   Kalau belum ada atau perangkat tidak lengkap, panel **Perangkat** terbuka dengan
   tombol **Deteksi Otomatis** dan daftar perangkat aktif.
2. Aplikasi memindahkan default output Windows ke `CABLE Input`, menyalakan output, dan
   menyetel volume output ke 40%.
3. Putar audio dari aplikasi apa pun; suara keluar ke semua output yang aktif.
4. Atur keras-pelannya dengan tombol volume Windows / keyboard atau tab **Master**.
5. Klik **Keluar** atau tutup jendela untuk berhenti (default output Windows dipulihkan).

## Panel GUI

| Panel / tombol | Fungsi |
|----------------|--------|
| **Status** (kiri atas) | Sumber, output, latensi, antrean, master volume, reverb, solo, log auto-pair |
| **Kalibrasi Semua** | Kalibrasi otomatis semua output (mikrofon) |
| **Bunyi Tes** | 3 bunyi klik di semua output |
| **Reset Trim** | Nol-kan trim semua output |
| **Simpan Konfigurasi** | Simpan trim dan latensi terukur ke `triple_sync.json` |
| **Trim** | Pilih output 1/2/3, ketik nilai ms atau pakai tombol -/+ 1, 10, 50 ms, solo, tes bunyi tiap 1 detik, kalibrasi otomatis satu output |
| **Mode** | Mode 0 stereo, mode 1 bass + side di output 3, mode 2 5.1; atur batas bass, volume side/surround, volume bass |
| **Reverb** | Level reverb stadion, ukuran ruang, redaman gema, predelay |
| **Master** | Master volume DSP 0-100 (disimpan ke `master.txt`) |
| **Perangkat** | Muat ulang daftar, deteksi otomatis, pilih peran Sumber/Utama/Tambahan/Surround, terapkan |
| **Keluar** | Hentikan engine dan pulihkan default output Windows |

Klik kotak angka untuk mengetik nilai, lalu Enter untuk menerapkan atau Esc untuk membatalkan.

## Konfigurasi (`triple_sync.json`)

Berkas JSON dengan field berikut (nilai lama dari `triple_sync.cfg` tetap dipertahankan saat
migrasi pertama):

| Field | Keterangan |
|-------|------------|
| `capture`, `cap_name` | ID dan nama endpoint sumber loopback (`CABLE Input`) |
| `out`, `out_name` | Array 3 ID dan nama endpoint output (utama, tambahan, surround); elemen ke-2 kosong = tidak dipakai |
| `lo` | Array 3 latensi terukur per output (mikro-detik, `null` = perkiraan) |
| `trim` | Array 3 trim manual per output (mikro-detik) |
| `mode` | `0` stereo, `1` bass+side di output 3, `2` 5.1 |
| `cutoff`, `side`, `bass` | Frekuensi batas bass (60-400 Hz), volume side/surround (0-300%), volume bass (0-300%) |
| `verb`, `vsize`, `vdamp`, `vpre` | Level reverb (0-100%), ukuran ruang (0-100%), redaman (0-100%), predelay (0-150 ms) |
| `vol` | Volume endpoint output yang disetel otomatis saat tersambung (0-100%) |
| `autodef` | `1` = default output Windows dipindah otomatis ke `CABLE Input` saat jalan; `0` = tidak |

Format `triple_sync.cfg` lama (`key=value`, mis. `capname`, `out0`, `lo2`, `trim0`) masih
dibaca untuk migrasi. Setelah migrasi, penyimpanan memakai `triple_sync.json`.

## Cara kerja singkat

- **Capture**: thread capture membuka endpoint sumber dengan flag loopback WASAPI, men-decode
  audio ke format internal 48 kHz, dan mendorong frame ke ring buffer bersama. Kalau tidak ada
  paket masuk, thread mengisi kekosongan dengan hening berdasarkan jam agar output tidak
  berhenti.
- **Render**: tiap output punya thread sendiri yang me-resolve perangkat (ID lalu nama) dan
  memompa frame dari ring buffer dengan target antrean `BASE_US` (80 ms) + selisih latensi
  output + trim, plus koreksi drift halus.
- **DSP**: filter low-pass untuk bass, pemisahan side/surround, reverb, dan
  limiter look-ahead yang diterapkan sama ke semua bus. Master gain = `master.txt` x volume
  input.
- **Pairing**: `src/bt.rs` memakai WinRT `DeviceInformation.Pairing` (tanpa dialog) untuk
  memasangkan perangkat, dengan API Bluetooth klasik (`windows` crate,
  `Win32_Devices_Bluetooth`) untuk inquiry, autentikasi tanpa PIN, dan pengaktifan layanan
  audio.
- **GUI**: `src/main.rs` menyiapkan tracing dan runtime tokio lalu menjalankan aplikasi GPUI.
  `src/app.rs` menyimpan status dan aksi, `src/ui.rs` merender jendela; kalibrasi berjalan di
  `tokio::spawn_blocking`, bunyi tes dan timer trim berjalan sebagai tugas tokio.

## Catatan

- Auto-pair hanya bekerja selama `triple_sync` berjalan dan perangkat Bluetooth berada dalam
  mode pairing/discoverable.
- Kalau headphone Bluetooth muncul di Setelan Windows sebagai `Bluetooth Peripheral Device`
  tanpa endpoint audio, atau pairing lamanya rusak, hapus perangkat itu dari Setelan Windows
  lalu aktifkan mode pairing. Aplikasi tidak menghapus pairing perangkat ini secara otomatis.
- Kalau audio terasa tidak sinkron setelah perangkat Bluetooth tersambung ulang, jalankan
  kalibrasi ulang (tombol **Kalibrasi Semua** atau kalibrasi satu output di panel **Trim**).
- `triple_sync.json`, `triple_sync.cfg`, `master.txt`, dan `triple_sync.log` tidak di-commit
  di repo ini karena berisi ID perangkat dan pengaturan lokal.
