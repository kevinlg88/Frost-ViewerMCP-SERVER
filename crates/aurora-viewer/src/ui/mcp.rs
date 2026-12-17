use super::sheet::{self, Tone};
use super::widgets::{self, ActionKind, Floater};
use crate::theme::Palette;
use aurora_mcp::setup::{Program, masked};
use egui::{RichText, Vec2};
use std::time::{Duration, Instant};

pub const WINDOW: &str = "mcp";

const COPIED_FOR: Duration = Duration::from_millis(1600);
const JUST_NOW: Duration = Duration::from_secs(60);
const LOWEST_PORT: u16 = 1024;

pub struct View<'a> {
    pub enabled: bool,
    pub fixed: bool,
    pub port: u16,
    pub running: Option<(u16, &'a str)>,
    pub failure: Option<&'a str>,
    pub client: Option<aurora_mcp::Client>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Enable(bool),
    Port(u16),
    NewKey,
}

#[derive(Default)]
pub struct Mcp {
    program: usize,
    copied_at: Option<Instant>,
    port: Option<u16>,
    confirm_key: bool,
}

impl Mcp {
    pub fn show(&mut self, ctx: &egui::Context, p: &Palette, view: &View, open: &mut bool) -> Option<Action> {
        if !*open {
            *self = Mcp {
                program: self.program,
                ..Default::default()
            };
            return None;
        }
        let mut action = None;
        let mut floater = Floater::new(
            WINDOW,
            aurora_i18n::tr!("mcp-title"),
            egui::pos2(360.0, 90.0),
            Vec2::new(560.0, 720.0),
        );
        floater.min_size = Vec2::new(440.0, 360.0);
        floater.show(ctx, p, open, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("mcp_setup")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    card(ui, p, "robot", aurora_i18n::tr!("mcp-access"), |ui| {
                        access(ui, p, view, &mut action)
                    });
                    if let Some((port, token)) = view.running {
                        card(ui, p, "copy-filled", aurora_i18n::tr!("mcp-connect"), |ui| {
                            self.connect(ui, p, port, token);
                        });
                    }
                    card(ui, p, "hand-stop", aurora_i18n::tr!("mcp-limits"), |ui| limits(ui, p));
                    card(ui, p, "settings-filled", aurora_i18n::tr!("mcp-advanced"), |ui| {
                        self.advanced(ui, p, view, &mut action);
                    });
                });
        });
        if view.client.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        action
    }

    fn connect(&mut self, ui: &mut egui::Ui, p: &Palette, port: u16, token: &str) {
        let other = aurora_i18n::tr!("mcp-program-other");
        let names = ["Claude Code", "Codex", "Cursor", "VS Code", other].map(|name| (name, true));
        if widgets::segmented(ui, p, &mut self.program, &names) {
            self.copied_at = None;
        }
        let program = Program::ALL[self.program];
        ui.add_space(10.0);
        note(ui, p.ink, how(program));
        ui.add_space(8.0);
        let shown = program.snippet(port, &masked(token));
        egui::Frame::new()
            .fill(p.bar)
            .corner_radius(ui.visuals().window_corner_radius)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(shown).monospace().size(12.0).color(p.ink)).wrap());
            });
        ui.add_space(8.0);
        let left = self.copied_at.and_then(|at| COPIED_FOR.checked_sub(at.elapsed()));
        let (icon, label) = if left.is_some() {
            ("check", aurora_i18n::tr!("about-copied"))
        } else {
            ("copy-filled", aurora_i18n::tr!("mcp-copy"))
        };
        if widgets::action_button(ui, p, icon, label, ActionKind::Primary, Vec2::new(0.0, 30.0)).clicked() {
            ui.ctx().copy_text(program.snippet(port, token));
            self.copied_at = Some(Instant::now());
        }
        if let Some(left) = left {
            ui.ctx().request_repaint_after(left);
        }
        ui.add_space(8.0);
        note(ui, p.muted, aurora_i18n::tr!("mcp-key-note"));
    }

    fn advanced(&mut self, ui: &mut egui::Ui, p: &Palette, view: &View, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(aurora_i18n::tr!("mcp-port")).size(12.5).color(p.ink));
            let mut port = self.port.unwrap_or(view.port);
            let field = egui::DragValue::new(&mut port)
                .range(LOWEST_PORT..=u16::MAX)
                .custom_formatter(|value, _| format!("{value:.0}"));
            let response = ui.add_enabled(!view.fixed, field);
            if response.changed() {
                self.port = Some(port);
            }
            if !response.has_focus()
                && !response.dragged()
                && let Some(port) = self.port.take()
                && port != view.port
            {
                *action = Some(Action::Port(port));
            }
        });
        ui.add_space(4.0);
        note(ui, p.muted, aurora_i18n::tr!("mcp-port-note"));
        if view.running.is_none() {
            return;
        }
        ui.add_space(12.0);
        if !self.confirm_key {
            let label = aurora_i18n::tr!("mcp-new-key");
            self.confirm_key = widgets::action_button(ui, p, "refresh", label, ActionKind::Flat, Vec2::new(0.0, 28.0)).clicked();
            return;
        }
        note(ui, p.ink, aurora_i18n::tr!("mcp-new-key-ask"));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let size = Vec2::new(0.0, 28.0);
            let replace = aurora_i18n::tr!("mcp-new-key");
            if widgets::action_button(ui, p, "refresh", replace, ActionKind::Danger, size).clicked() {
                *action = Some(Action::NewKey);
                self.confirm_key = false;
                self.copied_at = None;
            }
            if widgets::action_button(ui, p, "x", aurora_i18n::tr!("common-cancel"), ActionKind::Flat, size).clicked() {
                self.confirm_key = false;
            }
        });
    }
}

fn how(program: Program) -> &'static str {
    match program {
        Program::ClaudeCode => aurora_i18n::tr!("mcp-how-claude-code"),
        Program::Codex => aurora_i18n::tr!("mcp-how-codex"),
        Program::Cursor => aurora_i18n::tr!("mcp-how-cursor"),
        Program::VsCode => aurora_i18n::tr!("mcp-how-vs-code"),
        Program::Other => aurora_i18n::tr!("mcp-how-other"),
    }
}

fn card(ui: &mut egui::Ui, p: &Palette, icon: &str, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let mut card = sheet::card_begin(ui);
    sheet::card_title(&mut card.child, p, icon, title, None);
    card.child.add_space(8.0);
    add(&mut card.child);
    sheet::card_end(ui, p, card);
}

fn note(ui: &mut egui::Ui, color: egui::Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}

fn access(ui: &mut egui::Ui, p: &Palette, view: &View, action: &mut Option<Action>) {
    note(ui, p.muted, aurora_i18n::tr!("mcp-intro"));
    ui.add_space(10.0);
    let mut on = view.enabled;
    let label = RichText::new(aurora_i18n::tr!("mcp-allow")).size(13.0).color(p.ink);
    let changed = ui
        .add_enabled_ui(!view.fixed, |ui| widgets::switch_labeled_wrapped(ui, p, &mut on, label).changed())
        .inner;
    if changed {
        *action = Some(Action::Enable(on));
    }
    ui.add_space(10.0);
    if let Some((port, _)) = view.running {
        let text = aurora_i18n::tr!("mcp-on", address = format!("127.0.0.1:{port}"));
        sheet::pill(ui, p, Tone::Allow, "check", &text);
        ui.add_space(6.0);
        note(ui, p.muted, &client_text(view.client.as_ref()));
    } else if let Some(reason) = view.failure.filter(|_| view.enabled) {
        sheet::pill(ui, p, Tone::Deny, "x", aurora_i18n::tr!("mcp-failed"));
        ui.add_space(6.0);
        note(ui, p.muted, &aurora_i18n::tr!("mcp-failed-why", reason = reason.to_owned()));
    } else {
        sheet::pill(ui, p, Tone::Neutral, "", aurora_i18n::tr!("mcp-off"));
    }
}

fn client_text(client: Option<&aurora_mcp::Client>) -> String {
    let Some(client) = client else {
        return aurora_i18n::tr!("mcp-client-none").into();
    };
    let name = if client.name.is_empty() {
        aurora_i18n::tr!("mcp-client-unnamed").to_owned()
    } else {
        client.name.clone()
    };
    let ago = client.seen.elapsed();
    if ago < JUST_NOW {
        aurora_i18n::tr!("mcp-client-now", name = name)
    } else {
        aurora_i18n::tr!("mcp-client-ago", name = name, minutes = (ago.as_secs() / 60) as i64)
    }
}

fn limits(ui: &mut egui::Ui, p: &Palette) {
    let rows = [
        ("check", p.success, aurora_i18n::tr!("mcp-limit-does")),
        ("hand-stop", p.warn, aurora_i18n::tr!("mcp-limit-asks")),
        ("ban", p.danger, aurora_i18n::tr!("mcp-limit-never")),
    ];
    for (icon, tint, text) in rows {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            widgets::glyph(ui, icon, tint, 15.0);
            note(ui, p.ink, text);
        });
        ui.add_space(6.0);
    }
}
