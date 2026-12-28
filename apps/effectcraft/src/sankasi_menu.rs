//! Sankasi OS: the menu bar in the desktop's top bar. The app draws no menu row of its own when this runs.
//!
//! Built from [`effectcraft_ui_egui::native_menu`]'s spec of the engine's menu tree, the same spec the macOS bar
//! (`native_menu.rs`) lowers to NSMenu. Here it is lowered to the Sankasi application menu protocol (BL2965):
//!
//! - model: `$XDG_RUNTIME_DIR/sankasi/app-menus/<app-id>.json`, rewritten when its content changes;
//! - commands: the FIFO `$XDG_RUNTIME_DIR/sankasi/app-commands/<app-id>`, one item id per line, run through
//!   [`native_menu::activate`] exactly like a click in the in-window bar.
//!
//! [`SankasiBar::install`] returns `None` when this is not a Sankasi session; the in-window bar then stays.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use effectcraft_ui_egui::EffectcraftApp;
use effectcraft_ui_egui::native_menu::{self, NativeMenu, NativeNode};
use serde_json::{Value, json};

/// Whether this process runs in a Sankasi session.
fn in_sankasi_session() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.to_ascii_lowercase().contains("sankasi"))
        && std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|v| !v.is_empty())
}

pub struct SankasiBar {
    model: PathBuf,
    rx: Receiver<String>,
    spec: NativeMenu,
    state: Option<(u64, bool)>,
    written: String,
}

impl SankasiBar {
    pub fn install(ctx: &egui::Context) -> Option<Self> {
        if !in_sankasi_session() {
            return None;
        }
        let app_id = effectcraft_ui_egui::channel::app_id().to_owned();
        let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        let model = runtime.join("sankasi/app-menus").join(format!("{app_id}.json"));
        let inbox = runtime.join("sankasi/app-commands").join(&app_id);
        fs::create_dir_all(model.parent()?).ok()?;
        fs::create_dir_all(inbox.parent()?).ok()?;
        if !inbox.exists() {
            // std has no mkfifo and the workspace forbids unsafe code: the coreutils program makes it.
            let made = std::process::Command::new("mkfifo").arg(&inbox).status().ok()?;
            if !made.success() {
                return None;
            }
        }
        let (tx, rx) = channel();
        // Read and write, so the reader never sees end of file when the top bar closes its end.
        let fifo = fs::OpenOptions::new().read(true).write(true).open(&inbox).ok()?;
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("sankasi-menu-commands".into())
            .spawn(move || {
                for line in BufReader::new(fifo).lines() {
                    let Ok(line) = line else { break };
                    let line = line.trim().to_owned();
                    if !line.is_empty() && tx.send(line).is_err() {
                        break;
                    }
                    wake.request_repaint();
                }
            })
            .ok()?;
        Some(SankasiBar { model, rx, spec: NativeMenu::default(), state: None, written: String::new() })
    }

    /// Run what the top bar sent and keep the published model in step with the app (call once per frame).
    pub fn update(&mut self, app: &mut EffectcraftApp, ctx: &egui::Context) {
        app.ui.show_menu_bar = false;
        // BL11840: Ctrl+Q and Super+Q quit like the Quit row (the keymap binds Quit only on macOS).
        // egui's COMMAND is Super on Linux, so both modifiers must be checked; the close request runs
        // the app's unsaved-changes check first.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Q) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        while let Ok(id) = self.rx.try_recv() {
            if let Err(err) = native_menu::activate(app, ctx, &self.spec, &id) {
                log::warn!("menu: {err}");
            }
            self.state = None;
        }
        let key = (native_menu::state_key(app), native_menu::text_field_window(ctx).is_some());
        if self.state == Some(key) {
            return;
        }
        self.state = Some(key);
        let spec = native_menu::build_now(app, ctx);
        self.publish(&spec);
        self.spec = spec;
    }

    fn publish(&mut self, spec: &NativeMenu) {
        let menus: Vec<Value> = spec
            .menus
            .iter()
            .filter_map(|node| match node {
                NativeNode::Submenu { label, children } => {
                    let items = lower(children);
                    (!items.is_empty()).then(|| json!({"title": label, "items": items}))
                }
                _ => None,
            })
            .collect();
        let app_id = effectcraft_ui_egui::channel::app_id();
        let text = json!({"version": 2, "app": app_id, "menu": menus}).to_string();
        if text != self.written {
            let tmp = self.model.with_extension("json.tmp");
            if fs::write(&tmp, &text).is_ok() && fs::rename(&tmp, &self.model).is_ok() {
                self.written = text;
            }
        }
    }
}

impl Drop for SankasiBar {
    fn drop(&mut self) {
        // An app that ends takes its menu with it.
        let _ = fs::remove_file(&self.model);
    }
}

fn lower(nodes: &[NativeNode]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for node in nodes {
        match node {
            NativeNode::Separator => {
                if !out.is_empty() && !matches!(out.last(), Some(v) if v.get("separator").is_some()) {
                    out.push(json!({"separator": true}));
                }
            }
            NativeNode::Submenu { label, children } => {
                let sub = lower(children);
                if !sub.is_empty() {
                    out.push(json!({"label": label, "submenu": sub}));
                }
            }
            NativeNode::Item(item) => {
                let mut row = json!({"label": item.label, "command": item.id, "enabled": item.enabled && !item.command.is_empty()});
                if let Some(shortcut) = &item.shortcut {
                    row["shortcut"] = json!(shortcut);
                }
                if let Some(checked) = item.checked {
                    row["checked"] = json!(checked);
                }
                out.push(row);
            }
            // macOS-only rows (Services, Hide, Hide Others, Show All): the desktop has its own.
            NativeNode::Predefined { .. } => {}
        }
    }
    while matches!(out.last(), Some(v) if v.get("separator").is_some()) {
        out.pop();
    }
    out
}
