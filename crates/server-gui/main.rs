#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::time::Duration;

use eframe::egui;
use server::{start_server, ServerHandle, ServerRunConfig, ServerSnapshot};

#[derive(PartialEq, Eq)]
enum Tab {
    Users,
    Bans,
    Logs,
}

struct ServerGuiApp {
    rt: tokio::runtime::Runtime,
    handle: Option<ServerHandle>,
    bind_input: String,
    show_token: bool,
    status_error: Option<String>,
    copied_notice: Option<String>,
    active_tab: Tab,
    cached_logs: Vec<String>,
}

impl ServerGuiApp {
    fn new() -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Nie udało się utworzyć runtime Tokio");

        let mut app = Self {
            rt,
            handle: None,
            bind_input: "0.0.0.0:9988".to_string(),
            show_token: false,
            status_error: None,
            copied_notice: None,
            active_tab: Tab::Users,
            cached_logs: Vec::new(),
        };
        app.start();
        app
    }

    fn start(&mut self) {
        self.status_error = None;
        let bind_addr: SocketAddr = match self.bind_input.trim().parse() {
            Ok(a) => a,
            Err(_) => {
                self.status_error = Some("Podaj poprawny adres IP:PORT, np. 0.0.0.0:9988".into());
                return;
            }
        };

        let mut cfg = ServerRunConfig::default();
        cfg.bind_addr = bind_addr;

        let _guard = self.rt.enter();
        match start_server(cfg) {
            Ok(h) => {
                self.handle = Some(h);
            }
            Err(err) => {
                self.status_error = Some(format!("Nie udało się uruchomić serwera: {err}"));
            }
        }
    }

    fn stop(&mut self) {
        if let Some(h) = self.handle.take() {
            self.cached_logs = h.snapshot().logs;
            h.stop();
        }
    }
}

impl eframe::App for ServerGuiApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(250));

        let snap: Option<ServerSnapshot> = self.handle.as_ref().map(|h| h.snapshot());
        let running = snap.as_ref().map(|s| s.running).unwrap_or(false);

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("VoiceApp Server");
                ui.separator();

                ui.label("Nasłuch:");
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.bind_input).desired_width(135.0),
                );

                if running {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Zatrzymaj").color(egui::Color32::WHITE),
                            )
                            .fill(egui::Color32::from_rgb(190, 50, 50)),
                        )
                        .clicked()
                    {
                        self.stop();
                    }
                } else if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Uruchom serwer")
                                .color(egui::Color32::from_rgb(6, 33, 29)),
                        )
                        .fill(egui::Color32::from_rgb(20, 184, 166)),
                    )
                    .clicked()
                {
                    self.start();
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(ref s) = snap {
                        ui.label(
                            egui::RichText::new(format!(
                                "● Online  |  Połączenia: {}  |  Kanały: {}",
                                s.users.len(),
                                s.channels.len()
                            ))
                            .color(egui::Color32::from_rgb(52, 211, 153))
                            .strong(),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("● Offline")
                                .color(egui::Color32::from_rgb(156, 163, 175)),
                        );
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(ref err) = self.status_error {
                ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
                ui.add_space(6.0);
            }

            if let Some(ref s) = snap {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    egui::Grid::new("sec_grid")
                        .num_columns(3)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("Odcisk TLS (SHA-256):");
                            ui.monospace(&s.fingerprint);
                            if ui.button("Kopiuj").clicked() {
                                ctx.copy_text(s.fingerprint.clone());
                                self.copied_notice = Some("Skopiowano odcisk TLS.".into());
                            }
                            ui.end_row();

                            ui.strong("Token administratora:");
                            if self.show_token {
                                ui.monospace(&s.admin_token);
                            } else {
                                ui.monospace("••••••••••••••••••••••••••••••••");
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .button(if self.show_token { "Ukryj" } else { "Pokaż" })
                                    .clicked()
                                {
                                    self.show_token = !self.show_token;
                                }
                                if ui.button("Kopiuj").clicked() {
                                    ctx.copy_text(s.admin_token.clone());
                                    self.copied_notice = Some("Skopiowano token admina.".into());
                                }
                            });
                            ui.end_row();
                        });
                });
                if let Some(ref note) = self.copied_notice {
                    ui.colored_label(egui::Color32::from_rgb(45, 212, 191), note);
                }
                ui.add_space(8.0);
            }

            ui.horizontal(|ui| {
                let user_count = snap.as_ref().map(|s| s.users.len()).unwrap_or(0);
                let ban_count = snap
                    .as_ref()
                    .map(|s| s.banned_ips.len() + s.banned_identities.len())
                    .unwrap_or(0);

                ui.selectable_value(
                    &mut self.active_tab,
                    Tab::Users,
                    format!("Użytkownicy ({user_count})"),
                );
                ui.selectable_value(&mut self.active_tab, Tab::Bans, format!("Bany ({ban_count})"));
                ui.selectable_value(&mut self.active_tab, Tab::Logs, "Logi serwera");
            });
            ui.separator();

            match self.active_tab {
                Tab::Users => {
                    let Some(ref s) = snap else {
                        ui.label("Serwer jest zatrzymany.");
                        return;
                    };
                    if s.users.is_empty() {
                        ui.label("Brak połączonych użytkowników.");
                    } else {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            egui::Grid::new("users_table")
                                .striped(true)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    ui.strong("ID");
                                    ui.strong("Nick");
                                    ui.strong("Kanał");
                                    ui.strong("IP");
                                    ui.strong("Klucz Ed25519");
                                    ui.strong("Akcje");
                                    ui.end_row();

                                    for u in &s.users {
                                        ui.label(format!("#{}", u.user_id));
                                        let nick_txt = if u.is_admin {
                                            format!("{} [ADMIN]", u.nick)
                                        } else {
                                            u.nick.clone()
                                        };
                                        ui.label(nick_txt);
                                        ui.label(&u.room_name);
                                        ui.monospace(&u.remote_ip);
                                        ui.monospace(&u.identity_id);
                                        ui.horizontal(|ui| {
                                            if ui.button("Wyrzuć").clicked() {
                                                if let Some(ref h) = self.handle {
                                                    h.kick_user(
                                                        u.user_id,
                                                        "Wyrzucony z panelu serwera.",
                                                    );
                                                }
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new("Zbanuj").fill(
                                                        egui::Color32::from_rgb(160, 45, 45),
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                if let Some(ref h) = self.handle {
                                                    h.ban_user(
                                                        u.user_id,
                                                        "Zbanowany z panelu serwera.",
                                                    );
                                                }
                                            }
                                        });
                                        ui.end_row();
                                    }
                                });
                        });
                    }
                }
                Tab::Bans => {
                    let Some(ref s) = snap else {
                        ui.label("Uruchom serwer, aby zarządzać listą banów.");
                        return;
                    };
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.strong("Zbanowane adresy IP:");
                        if s.banned_ips.is_empty() {
                            ui.label("Brak.");
                        } else {
                            for ip in &s.banned_ips {
                                ui.horizontal(|ui| {
                                    ui.monospace(ip);
                                    if ui.button("Odbanuj").clicked() {
                                        if let Some(ref h) = self.handle {
                                            h.unban_ip(ip);
                                        }
                                    }
                                });
                            }
                        }

                        ui.add_space(10.0);
                        ui.strong("Zbanowane klucze Ed25519:");
                        if s.banned_identities.is_empty() {
                            ui.label("Brak.");
                        } else {
                            for key in &s.banned_identities {
                                ui.horizontal(|ui| {
                                    ui.monospace(key);
                                    if ui.button("Odbanuj").clicked() {
                                        if let Some(ref h) = self.handle {
                                            h.unban_identity(key);
                                        }
                                    }
                                });
                            }
                        }
                    });
                }
                Tab::Logs => {
                    ui.horizontal(|ui| {
                        if ui.button("Wyczyść logi").clicked() {
                            if let Some(ref h) = self.handle {
                                h.clear_logs();
                            }
                            self.cached_logs.clear();
                        }
                    });
                    ui.add_space(4.0);
                    let logs = snap
                        .as_ref()
                        .map(|s| &s.logs)
                        .unwrap_or(&self.cached_logs);
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in logs {
                                ui.monospace(line);
                            }
                        });
                }
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([860.0, 560.0])
            .with_min_inner_size([680.0, 440.0]),
        ..Default::default()
    };

    eframe::run_native(
        "VoiceApp Server",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(ServerGuiApp::new()))
        }),
    )
}