use crate::app::{Field, Panel, TripleSyncApp};
use gpui::{div, prelude::*, px, rgb, App, ClickEvent, Context, Div, ElementId, FontWeight, IntoElement, KeyDownEvent, MouseButton, Render, SharedString, Stateful, Window};

const C_BG: u32 = 0x0d0f15;
const C_PANEL: u32 = 0x151923;
const C_BORDER: u32 = 0x2a3245;
const C_TEXT: u32 = 0xe6ebf5;
const C_MUTED: u32 = 0x93a0b8;
const C_ACCENT: u32 = 0x6d7cff;
const C_GREEN: u32 = 0x3ddc97;
const C_AMBER: u32 = 0xf5b942;
const C_RED: u32 = 0xff7b8a;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Normal,
    Primary,
    Danger,
    Toggle(bool),
}

fn btn<F>(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: Kind, disabled: bool, on_click: F) -> Stateful<Div>
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let (bg, hover, border, fg) = match kind {
        Kind::Primary => (0x4b5bf5, 0x6372ff, 0x8490ff, 0xffffff),
        Kind::Danger => (0x3a1d26, 0x552b37, 0x7c3a49, 0xff9aa8),
        Kind::Toggle(true) => (0x1c3f37, 0x255449, 0x3ddc97, 0xa9f7dc),
        _ => (0x1d2332, 0x2a3248, 0x313b52, 0xdfe5f0),
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .opacity(if disabled { 0.4 } else { 1.0 })
        .hover(move |s| if disabled { s } else { s.bg(rgb(hover)).border_color(rgb(0x55648a)) })
        .on_click(move |e, w, cx| {
            if !disabled {
                on_click(e, w, cx);
            }
        })
        .child(label.into())
}

fn field_box<F>(id: impl Into<ElementId>, text: String, active: bool, width: f32, disabled: bool, on_click: F) -> Stateful<Div>
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(width))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(if active { C_ACCENT } else { C_BORDER }))
        .bg(rgb(if active { 0x1a2140 } else { 0x0f131c }))
        .text_color(rgb(if active { 0xffffff } else { C_TEXT }))
        .font_family("Consolas")
        .text_sm()
        .opacity(if disabled { 0.45 } else { 1.0 })
        .hover(move |s| if disabled { s } else { s.border_color(rgb(C_ACCENT)) })
        .on_click(move |e, w, cx| {
            if !disabled {
                on_click(e, w, cx);
            }
        })
        .child(text)
}

fn card(title: &'static str, body: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(rgb(C_PANEL))
        .border_1()
        .border_color(rgb(C_BORDER))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(C_MUTED))
                .child(title),
        )
        .child(body)
}

fn muted(text: impl Into<SharedString>) -> impl IntoElement {
    div().text_sm().text_color(rgb(C_MUTED)).child(text.into())
}

impl TripleSyncApp {
    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_4()
            .py_3()
            .bg(rgb(0x11141d))
            .border_b_1()
            .border_color(rgb(C_BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(rgb(0xffffff)).child("triple_sync"))
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(0x1c2440))
                            .border_1()
                            .border_color(rgb(0x33406b))
                            .text_xs()
                            .text_color(rgb(0xaab8ff))
                            .child("Multi-output audio"),
                    ),
            )
            .child(
                btn("exit_top", "Keluar", Kind::Danger, false, cx.listener(|this, _, _, cx| {
                    this.shutdown();
                    cx.quit();
                })),
            )
    }

    fn sidebar(&mut self) -> impl IntoElement {
        let busy = self.busy.is_some();
        let has_engine = self.engine.is_some();
        let dot = if has_engine { C_GREEN } else if busy { C_AMBER } else { C_RED };
        let state_label = if busy { "KALIBRASI" } else if has_engine { "AKTIF" } else { "BERHENTI" };
        let status_lines: Vec<String> = self.status.lines().map(|l| l.to_string()).collect();
        let log_lines: Vec<String> = self.logs.iter().rev().take(18).rev().cloned().collect();
        let warn = !self.default_ok && self.cfg.autodef != 0 && (!self.cfg.capture.is_empty() || !self.cfg.cap_name.is_empty());

        let mut col = div().flex().flex_col().gap_3().w(px(400.)).flex_none().min_h(px(0.));
        col = col.child(card(
            "STATUS",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size_2().rounded_full().bg(rgb(dot)))
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(dot)).child(state_label)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(rgb(C_TEXT))
                        .children(status_lines.into_iter().map(|l| div().child(l))),
                ),
        ));
        if warn {
            col = col.child(
                div()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(0x2d2412))
                    .border_1()
                    .border_color(rgb(0x6b5220))
                    .text_xs()
                    .text_color(rgb(C_AMBER))
                    .child("Suara belum masuk ke aplikasi. Buka Settings > System > Sound, lalu pilih CABLE Input sebagai Output."),
            );
        }
        col.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(rgb(C_PANEL))
                .border_1()
                .border_color(rgb(C_BORDER))
                .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(C_MUTED)).child("LOG"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(rgb(0xb9c4d8))
                        .overflow_hidden()
                        .children(log_lines.into_iter().map(|l| div().child(l))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_1()
                .text_xs()
                .text_color(rgb(0x67738c))
                .child("triple_sync: multi-output audio sync"),
        )
    }

    fn quick_actions(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy.is_some();
        let no_engine = self.engine.is_none() || busy;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(btn("act_calib_all", "Kalibrasi Semua", Kind::Primary, busy, cx.listener(|this, _, _, cx| {
                this.start_calib(None);
                cx.notify();
            })))
            .child(btn("act_level", "Samakan Volume", Kind::Normal, no_engine, cx.listener(|this, _, _, cx| {
                this.start_level();
                cx.notify();
            })))
            .child(btn("act_level_reset", "Reset Volume", Kind::Normal, no_engine, cx.listener(|this, _, _, cx| {
                this.reset_level();
                cx.notify();
            })))
            .child(btn("act_tone", "Bunyi Tes", Kind::Normal, no_engine, cx.listener(|this, _, _, cx| {
                this.tone_test();
                cx.notify();
            })))
            .child(btn("act_reset_trim", "Reset Trim", Kind::Normal, busy, cx.listener(|this, _, _, cx| {
                this.reset_trim();
                cx.notify();
            })))
            .child(btn("act_autocal", if self.cfg.autocal != 0 { "Auto-kalibrasi: aktif" } else { "Auto-kalibrasi: mati" }, Kind::Toggle(self.cfg.autocal != 0), busy, cx.listener(|this, _, _, cx| {
                this.toggle_autocal();
                cx.notify();
            })))
            .child(btn("act_save", "Simpan Konfigurasi", Kind::Normal, busy, cx.listener(|this, _, _, cx| {
                this.save_cfg();
                cx.notify();
            })))
    }

    fn tabs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.panel;
        let tabs = [
            (Panel::Trim, "tab_trim", "Trim"),
            (Panel::Mix, "tab_mix", "Mode"),
            (Panel::Reverb, "tab_reverb", "Reverb"),
            (Panel::Master, "tab_master", "Master"),
            (Panel::Devices, "tab_devices", "Perangkat"),
        ];
        div()
            .flex()
            .items_center()
            .gap_2()
            .children(tabs.into_iter().map(|(p, id, label)| {
                btn(id, label, Kind::Toggle(cur == p), false, cx.listener(move |this, _, _, cx| {
                    this.select_panel(p);
                    cx.notify();
                }))
            }))
    }

    fn trim_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy.is_some();
        let has_engine = self.engine.is_some() && !busy;
        let out = self.trim.out;
        let name = self.names[out].clone();
        let out_buttons = (0..3).map(|i| {
            let used = !(self.cfg.out[i].is_empty() && self.cfg.out_name[i].is_empty());
            btn(
                match i {
                    0 => "trim_out1",
                    1 => "trim_out2",
                    _ => "trim_out3",
                },
                format!("Output {}", i + 1),
                Kind::Toggle(out == i),
                !used || busy,
                cx.listener(move |this, _, _, cx| {
                    this.select_trim_out(i);
                    cx.notify();
                }),
            )
            .into_any_element()
        });
        let steps: [(&'static str, &'static str, i64); 7] = [
            ("trim_m50", "-50 ms", -50_000),
            ("trim_m10", "-10 ms", -10_000),
            ("trim_m1", "-1 ms", -1_000),
            ("trim_zero", "Reset", i64::MIN),
            ("trim_p1", "+1 ms", 1_000),
            ("trim_p10", "+10 ms", 10_000),
            ("trim_p50", "+50 ms", 50_000),
        ];
        let field_text = self.field_text(Field::Trim);
        let field_active = self.field == Some(Field::Trim);
        let solo = self.trim.solo;
        let tick_on = self.trim.tick_on.load(std::sync::atomic::Ordering::Relaxed);
        let trim_ms = self.cfg.trim[out] as f64 / 1000.0;
        let out_label = if name.is_empty() { String::from("-") } else { name };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                muted("Pilih output, nyalakan \"Tes bunyi tiap 1 detik\", lalu geser trim sampai semua bunyi klik terdengar bersamaan."),
            )
            .child(div().flex().items_center().gap_2().children(out_buttons))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(div().text_sm().text_color(rgb(C_TEXT)).child(format!("Trim output {} ({})", out + 1, out_label)))
                    .child(field_box("trim_field", field_text, field_active, 96., busy, cx.listener(|this, _, window, cx| {
                        this.begin_field(Field::Trim, window, cx);
                    })))
                    .child(div().text_sm().text_color(rgb(C_MUTED)).child("ms"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(if trim_ms >= 0.0 { C_GREEN } else { C_AMBER }))
                            .child(format!("nilai {:+.1} ms", trim_ms)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .children(steps.into_iter().map(|(id, label, delta)| {
                        btn(id, label, Kind::Normal, busy, cx.listener(move |this, _, _, cx| {
                            if delta == i64::MIN {
                                this.set_field(Field::Trim, 0.0);
                            } else {
                                this.adjust_trim(delta);
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(btn("trim_solo", if solo { "Solo: aktif" } else { "Solo output ini" }, Kind::Toggle(solo), !has_engine, cx.listener(|this, _, _, cx| {
                        this.toggle_solo();
                        cx.notify();
                    })))
                    .child(btn("trim_tick", if tick_on { "Tes berkala: aktif" } else { "Tes bunyi tiap 1 detik" }, Kind::Toggle(tick_on), !has_engine, cx.listener(|this, _, _, cx| {
                        this.toggle_tick();
                        cx.notify();
                    })))
                    .child(btn("trim_done", "Selesai & Simpan", Kind::Primary, busy, cx.listener(|this, _, _, cx| {
                        this.finish_trim();
                        this.log("Trim disimpan.");
                        cx.notify();
                    }))),
            )
            .child(
                muted("Klik kotak angka untuk mengetik nilai ms lalu Enter (Esc = batal). Rentang -500 sampai +800 ms. Tombol cepat: -/+ 1, 10, 50 ms."),
            )
    }

    fn num_row(&mut self, cx: &mut Context<Self>, label: &'static str, f: Field, id_base: &'static str, step: f64, unit: &'static str, width: f32) -> impl IntoElement {
        let busy = self.busy.is_some();
        let text = self.field_text(f);
        let active = self.field == Some(f);
        let id_minus = format!("{}_minus", id_base);
        let id_plus = format!("{}_plus", id_base);
        let id_field = format!("{}_field", id_base);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(240.)).text_sm().text_color(rgb(C_TEXT)).child(label))
            .child(btn(id_minus, "-", Kind::Normal, busy, cx.listener(move |this, _, _, cx| {
                this.nudge(f, -step);
                cx.notify();
            })))
            .child(field_box(id_field, text, active, width, busy, cx.listener(move |this, _, window, cx| {
                this.begin_field(f, window, cx);
            })))
            .child(btn(id_plus, "+", Kind::Normal, busy, cx.listener(move |this, _, _, cx| {
                this.nudge(f, step);
                cx.notify();
            })))
            .child(div().text_sm().text_color(rgb(C_MUTED)).child(unit))
    }

    fn mix_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy.is_some();
        let mode = self.cfg.mode;
        let modes = [
            (0u8, "mode0", "Mode 0: stereo di ketiga output"),
            (1u8, "mode1", "Mode 1: stereo, output 3 = bass + side"),
            (2u8, "mode2", "Mode 2: 5.1 (depan, center, surround + LFE + bass)"),
        ];
        let mode_buttons = modes.into_iter().map(|(m, id, label)| {
            btn(id, label, Kind::Toggle(mode == m), busy, cx.listener(move |this, _, _, cx| {
                this.set_mode(m);
                cx.notify();
            }))
            .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("Pilih mode campuran. Output 1 = utama, output 2 = tambahan (opsional, center di mode 5.1), output 3 = surround."))
            .child(div().flex().flex_col().gap_2().children(mode_buttons))
            .child(self.num_row(cx, "Batas bass Hz (60-400)", Field::Cutoff, "mix_cutoff", 10.0, "Hz", 90.))
            .child(self.num_row(cx, "Volume side/surround % (0-300)", Field::Side, "mix_side", 10.0, "%", 90.))
            .child(self.num_row(cx, "Volume bass % (0-300)", Field::Bass, "mix_bass", 10.0, "%", 90.))
            .child(btn("mix_apply", "Terapkan & Simpan", Kind::Primary, busy, cx.listener(|this, _, _, cx| {
                this.apply_mix();
                this.log("Mode campuran tersimpan.");
                cx.notify();
            })))
            .child(muted("Mode 0 memakai stereo murni di semua output. Mode 1 menambahkan bass dan side ke output 3. Mode 2 memakai kanal 5.1 penuh dari sumber loopback."))
    }

    fn reverb_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy.is_some();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("Efek reverb stadion: gema panjang, paling terasa di speaker tambahan/surround. 0 = mati. Sekitar 25-45% sudah terasa seperti stadion/gedung besar."))
            .child(self.num_row(cx, "Jumlah reverb % (0-100)", Field::Verb, "verb_amount", 5.0, "%", 90.))
            .child(self.num_row(cx, "Ukuran ruang / panjang gema % (0-100)", Field::Vsize, "verb_size", 5.0, "%", 90.))
            .child(self.num_row(cx, "Redam gema (makin besar = makin tenggelam) % (0-100)", Field::Vdamp, "verb_damp", 5.0, "%", 90.))
            .child(self.num_row(cx, "Jeda awal gema (predelay) ms (0-150)", Field::Vpre, "verb_pre", 5.0, "ms", 90.))
            .child(btn("verb_apply", "Terapkan & Simpan", Kind::Primary, busy, cx.listener(|this, _, _, cx| {
                this.apply_mix();
                this.log("Efek reverb tersimpan.");
                cx.notify();
            })))
    }

    fn master_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.field_text(Field::Master);
        let active = self.field == Some(Field::Master);
        let val = crate::dsp::MASTER.load(std::sync::atomic::Ordering::Relaxed);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("Master volume DSP (disimpan ke master.txt). Volume input Windows (tombol F2/F3) tampil di status dan ikut mengalikan master volume saat loopback."))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(200.)).text_sm().text_color(rgb(C_TEXT)).child("Master volume %"))
                    .child(btn("master_m5", "-5", Kind::Normal, false, cx.listener(|this, _, _, cx| {
                        this.nudge_master(-5);
                        cx.notify();
                    })))
                    .child(field_box("master_field", text, active, 96., false, cx.listener(|this, _, window, cx| {
                        this.begin_field(Field::Master, window, cx);
                    })))
                    .child(btn("master_p5", "+5", Kind::Normal, false, cx.listener(|this, _, _, cx| {
                        this.nudge_master(5);
                        cx.notify();
                    })))
                    .child(div().text_xs().text_color(rgb(C_ACCENT)).child(format!("efektif DSP {}%", val))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children([0i32, 25, 50, 75, 100].into_iter().map(|v| {
                        btn(
                            match v {
                                0 => "master_set0",
                                25 => "master_set25",
                                50 => "master_set50",
                                75 => "master_set75",
                                _ => "master_set100",
                            },
                            format!("{}%", v),
                            Kind::Toggle(val == v as u32),
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.set_field(Field::Master, v as f64);
                                cx.notify();
                            }),
                        )
                        .into_any_element()
                    })),
            )
            .child(muted("Klik kotak angka untuk mengetik nilai 0-100 lalu Enter. Nilai tersimpan otomatis ke master.txt."))
    }

    fn devices_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy.is_some();
        let list = self.pick.list.clone();
        let sel_name = |s: Option<usize>| -> String {
            s.and_then(|i| list.get(i))
                .map(|d| d.name.clone())
                .unwrap_or_else(|| String::from("-"))
        };
        let summary = format!(
            "Sumber: {} | Utama: {} | Tambahan: {} | Surround: {}",
            sel_name(self.pick.cap),
            sel_name(self.pick.out[0]),
            sel_name(self.pick.out[1]),
            sel_name(self.pick.out[2])
        );
        let err = self.pick.err.clone();
        let rows = list.iter().enumerate().map(|(i, d)| {
            let cap_sel = self.pick.cap == Some(i);
            let o0_sel = self.pick.out[0] == Some(i);
            let o1_sel = self.pick.out[1] == Some(i);
            let o2_sel = self.pick.out[2] == Some(i);
            div()
                .id(("dev_row", i))
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(rgb(0x111621))
                .border_1()
                .border_color(rgb(0x222b3d))
                .child(div().w(px(24.)).text_xs().font_family("Consolas").text_color(rgb(C_MUTED)).child(format!("{}", i + 1)))
                .child(div().flex_1().min_w(px(0.)).truncate().text_sm().text_color(rgb(C_TEXT)).child(d.name.clone()))
                .child(btn("dev_cap", "Sumber", Kind::Toggle(cap_sel), busy, cx.listener(move |this, _, _, cx| {
                    this.pick.cap = Some(i);
                    cx.notify();
                })))
                .child(btn("dev_o0", "Utama", Kind::Toggle(o0_sel), busy, cx.listener(move |this, _, _, cx| {
                    this.pick.out[0] = Some(i);
                    cx.notify();
                })))
                .child(btn("dev_o1", "Tambahan", Kind::Toggle(o1_sel), busy, cx.listener(move |this, _, _, cx| {
                    this.pick.out[1] = if this.pick.out[1] == Some(i) { None } else { Some(i) };
                    cx.notify();
                })))
                .child(btn("dev_o2", "Surround", Kind::Toggle(o2_sel), busy, cx.listener(move |this, _, _, cx| {
                    this.pick.out[2] = Some(i);
                    cx.notify();
                })))
        });
        let mut col = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("Pilih perangkat sumber loopback (biasanya CABLE Input) dan tiga output. Output tambahan opsional. Pengaturan mode, reverb, dan master volume yang sekarang tetap dipertahankan."))
            .child(div().text_xs().font_family("Consolas").text_color(rgb(C_TEXT)).child(summary))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(btn("dev_reload", "Muat Ulang Daftar", Kind::Normal, busy, cx.listener(|this, _, _, cx| {
                        this.reload_devices();
                        cx.notify();
                    })))
                    .child(btn("dev_auto", "Deteksi Otomatis", Kind::Normal, busy, cx.listener(|this, _, _, cx| {
                        this.auto_pick_devices();
                        cx.notify();
                    })))
                    .child(btn("dev_apply", "Terapkan Perangkat", Kind::Primary, busy, cx.listener(|this, _, _, cx| {
                        this.apply_devices();
                        cx.notify();
                    }))),
            );
        if !err.is_empty() {
            col = col.child(div().text_sm().text_color(rgb(C_RED)).child(err));
        }
        if list.is_empty() {
            col = col.child(muted("Tidak ada perangkat output aktif. Sambungkan perangkat lalu tekan Muat Ulang Daftar."));
        }
        col.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .id("dev_list")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .children(rows),
        )
    }

    fn panel_body(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.panel;
        let busy = self.busy.clone();
        let mut col = div().flex().flex_col().gap_3().flex_1().min_h(px(0.));
        if let Some(b) = busy {
            col = col.child(
                div()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(0x2d2412))
                    .border_1()
                    .border_color(rgb(0x6b5220))
                    .text_sm()
                    .text_color(rgb(C_AMBER))
                    .child(format!("Sedang berjalan: {} ... tombol lain dinonaktifkan sampai selesai.", b)),
            );
        }
        match p {
            Panel::Trim => col.child(card("KALIBRASI MANUAL (TRIM MS)", self.trim_panel(cx))),
            Panel::Mix => col.child(card("MODE CAMPURAN", self.mix_panel(cx))),
            Panel::Reverb => col.child(card("EFEK REVERB STADION", self.reverb_panel(cx))),
            Panel::Master => col.child(card("MASTER VOLUME", self.master_panel(cx))),
            Panel::Devices => col.child(card("PILIH PERANGKAT", self.devices_panel(cx))),
        }
    }
}

impl Render for TripleSyncApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| this.on_key(ev, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(C_BG))
            .text_color(rgb(C_TEXT))
            .font_family("Segoe UI")
            .child(self.header(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .gap_3()
                    .p_3()
                    .child(self.sidebar())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .gap_3()
                            .child(self.quick_actions(cx))
                            .child(self.tabs(cx))
                            .child(self.panel_body(cx)),
                    ),
            )
    }
}
