#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bt;
mod calib;
mod config;
mod dsp;
mod engine;
mod ui;
mod win;

use app::{refresh, valid, TripleSyncApp};
use config::Config;
use gpui::prelude::*;
use gpui::{px, size, App, AppContext, Bounds, Entity, Global, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_platform::application;
use std::fs;
use std::sync::atomic::Ordering::Relaxed;
use tracing_subscriber::fmt::writer::MakeWriterExt;

struct KeepAlive {
    _entity: Entity<TripleSyncApp>,
}

impl Global for KeepAlive {}

fn init_logging() -> tracing_appender::non_blocking::WorkerGuard {
    let path = config::app_path("triple_sync.log");
    let dir = path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let file = tracing_appender::rolling::never(dir, "triple_sync.log");
    let (nb, guard) = tracing_appender::non_blocking(file);
    let _ = tracing_subscriber::fmt()
        .with_writer(nb.with_max_level(tracing::Level::INFO))
        .with_ansi(false)
        .with_target(true)
        .try_init();
    guard
}

fn main() {
    let _log_guard = init_logging();
    tracing::info!("triple_sync dimulai");
    if let Some(n) = fs::read_to_string(config::app_path("master.txt"))
        .ok()
        .and_then(|t| t.trim().parse::<u32>().ok())
    {
        dsp::MASTER.store(n.min(100), Relaxed);
    }
    win::com_init_sta();
    win::timer_begin();
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("gagal membuat runtime tokio: {}", e);
            win::timer_end();
            win::com_uninit();
            return;
        }
    };
    let (cfg_opt, list) = match win::Enumerator::new() {
        Ok(en) => {
            let list = en.list(0).unwrap_or_default();
            let cfg = Config::load().filter(|c| valid(&en, c)).map(|mut c| {
                refresh(&en, &mut c);
                if let Err(e) = c.save() {
                    tracing::error!("{}", e);
                }
                c
            });
            (cfg, list)
        }
        Err(e) => {
            tracing::error!("{}", e);
            (None, Vec::new())
        }
    };
    let rt_handle = rt.handle().clone();
    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1180.), px(780.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("triple_sync".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            ..Default::default()
        };
        let rt_for_app = rt_handle.clone();
        let cfg_for_app = cfg_opt.clone();
        let list_for_app = list.clone();
        cx.open_window(options, move |window, cx| {
            let entity = cx.new(|cx| TripleSyncApp::new(cx, rt_for_app.clone(), cfg_for_app.clone(), list_for_app.clone()));
            cx.set_global(KeepAlive { _entity: entity.clone() });
            let handle = entity.read(cx).focus.clone();
            window.focus(&handle, cx);
            entity
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    drop(rt);
    win::timer_end();
    win::com_uninit();
    tracing::info!("triple_sync selesai");
}
