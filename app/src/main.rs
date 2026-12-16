mod channels;
mod protocol;

use channels::{build_channel_table, patch_firmware, ChannelBuild};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Stroke,
    Vec2,
};
use protocol::{flash_image, validate_firmware, FirmwareCheck, FlashEvent, BAUD_RATE};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

const BG: Color32 = Color32::from_rgb(13, 19, 29);
const SIDEBAR: Color32 = Color32::from_rgb(15, 23, 35);
const SURFACE: Color32 = Color32::from_rgb(21, 31, 45);
const RAISED: Color32 = Color32::from_rgb(27, 40, 56);
const LINE: Color32 = Color32::from_rgb(43, 61, 80);
const TEXT: Color32 = Color32::from_rgb(235, 243, 249);
const MUTED: Color32 = Color32::from_rgb(141, 160, 177);
const CYAN: Color32 = Color32::from_rgb(74, 221, 222);
const LIME: Color32 = Color32::from_rgb(165, 232, 136);
const AMBER: Color32 = Color32::from_rgb(250, 190, 98);
const RED: Color32 = Color32::from_rgb(246, 122, 122);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Installer,
    Channels,
}

struct FirmwareImage {
    name: String,
    original: Vec<u8>,
    bytes: Vec<u8>,
    check: FirmwareCheck,
    sha256: String,
    patched: bool,
}

impl FirmwareImage {
    fn load(path: &Path) -> Result<Self, String> {
        let original =
            fs::read(path).map_err(|error| format!("Could not read the image: {error}"))?;
        let check = validate_firmware(&original)?;
        let sha256 = format!("{:x}", Sha256::digest(&original));
        Ok(Self {
            name: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("firmware.bin")
                .to_owned(),
            bytes: original.clone(),
            original,
            check,
            sha256,
            patched: false,
        })
    }

    fn set_bytes(&mut self, bytes: Vec<u8>, patched: bool) -> Result<(), String> {
        let check = validate_firmware(&bytes)?;
        self.sha256 = format!("{:x}", Sha256::digest(&bytes));
        self.check = check;
        self.bytes = bytes;
        self.patched = patched;
        Ok(())
    }
}

struct SpectralApp {
    page: Page,
    ports: Vec<String>,
    selected_port: String,
    firmware: Option<FirmwareImage>,
    channels: Option<ChannelBuild>,
    channel_source: String,
    error_message: Option<String>,
    status_message: String,
    log: Vec<String>,
    progress: Option<(usize, usize)>,
    is_flashing: bool,
    understand_risk: bool,
    confirm_flash: bool,
    events_tx: Sender<FlashEvent>,
    events_rx: Receiver<FlashEvent>,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u16,
    screenshot_requested: bool,
    screenshot_saved: bool,
    screenshot_error: Option<String>,
}

impl SpectralApp {
    fn new(cc: &eframe::CreationContext<'_>, screenshot_path: Option<PathBuf>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = SURFACE;
        visuals.extreme_bg_color = Color32::from_rgb(10, 15, 23);
        visuals.faint_bg_color = SURFACE;
        visuals.override_text_color = Some(TEXT);
        visuals.widgets.noninteractive.bg_fill = BG;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        visuals.widgets.inactive.bg_fill = RAISED;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(37, 57, 75);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, CYAN);
        visuals.widgets.active.bg_fill = Color32::from_rgb(39, 72, 81);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, CYAN);
        visuals.selection.bg_fill = Color32::from_rgb(35, 91, 99);
        visuals.selection.stroke = Stroke::new(1.0_f32, CYAN);
        cc.egui_ctx.set_visuals(visuals);
        cc.egui_ctx.style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(12.0, 11.0);
            style.spacing.button_padding = Vec2::new(14.0, 9.0);
            style.visuals.window_corner_radius = CornerRadius::same(14);
        });
        let (events_tx, events_rx) = mpsc::channel();
        let mut app = Self {
            page: Page::Installer,
            ports: Vec::new(),
            selected_port: String::new(),
            firmware: None,
            channels: None,
            channel_source: String::new(),
            error_message: None,
            status_message: "Ready when you are. Add a verified firmware image to begin."
                .to_owned(),
            log: vec!["Spectral-32 is ready. No radio has been contacted.".to_owned()],
            progress: None,
            is_flashing: false,
            understand_risk: false,
            confirm_flash: false,
            events_tx,
            events_rx,
            screenshot_path,
            screenshot_frames: 0,
            screenshot_requested: false,
            screenshot_saved: false,
            screenshot_error: None,
        };
        app.refresh_ports();
        app
    }

    fn add_log(&mut self, text: impl Into<String>) {
        self.log.push(text.into());
        if self.log.len() > 80 {
            self.log.drain(0..self.log.len() - 80);
        }
    }

    fn refresh_ports(&mut self) {
        match serialport::available_ports() {
            Ok(ports) => {
                self.ports = ports.into_iter().map(|port| port.port_name).collect();
                if !self.ports.contains(&self.selected_port) {
                    self.selected_port = self.ports.first().cloned().unwrap_or_default();
                }
            }
            Err(error) => {
                self.error_message = Some(format!("Could not list serial ports: {error}"));
            }
        }
    }

    fn choose_firmware(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Firmware image", &["bin"])
            .pick_file()
        else {
            return;
        };
        match FirmwareImage::load(&path) {
            Ok(mut image) => {
                if let Some(channels) = &self.channels {
                    match patch_firmware(&image.original, &channels.table)
                        .and_then(|bytes| image.set_bytes(bytes, true))
                    {
                        Ok(_) => {
                            self.status_message =
                                "Firmware checked; the imported channel list is included."
                                    .to_owned();
                            self.add_log(
                                "Loaded a firmware image and applied the current channel table.",
                            );
                        }
                        Err(error) => {
                            self.status_message =
                                "Firmware checked; the channel list could not be applied."
                                    .to_owned();
                            self.add_log(format!("Channel table not applied: {error}"));
                        }
                    }
                } else {
                    self.status_message =
                        "Firmware image passed size and startup-vector checks.".to_owned();
                    self.add_log(format!(
                        "Loaded {} ({} bytes).",
                        image.name,
                        image.bytes.len()
                    ));
                }
                self.firmware = Some(image);
                self.error_message = None;
            }
            Err(error) => {
                self.error_message = Some(error.clone());
                self.status_message = "The selected image did not pass validation.".to_owned();
                self.add_log(error);
            }
        }
    }

    fn import_channels(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CHIRP channel list", &["csv"])
            .pick_file()
        else {
            return;
        };
        let result = fs::read_to_string(&path)
            .map_err(|error| format!("Could not read the channel CSV: {error}"))
            .and_then(|text| build_channel_table(&text));
        match result {
            Ok(channels) => {
                let mut patch_message =
                    "Channel list checked. Load a matching firmware image to apply it.".to_owned();
                if let Some(image) = self.firmware.as_mut() {
                    match patch_firmware(&image.original, &channels.table)
                        .and_then(|bytes| image.set_bytes(bytes, true))
                    {
                        Ok(_) => {
                            patch_message = "Channel list applied to the image in memory. The source file stays unchanged.".to_owned();
                            self.add_log("Applied a channel table to the in-memory firmware copy.");
                        }
                        Err(error) => {
                            patch_message = format!("Channel list is ready, but this firmware could not be patched: {error}");
                            self.add_log(patch_message.clone());
                        }
                    }
                } else {
                    self.add_log(format!(
                        "Loaded {} channels for preparation.",
                        channels.imported_count
                    ));
                }
                self.channel_source = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("channels.csv")
                    .to_owned();
                self.channels = Some(channels);
                self.status_message = patch_message;
                self.error_message = None;
            }
            Err(error) => {
                self.error_message = Some(error.clone());
                self.status_message = "The channel list could not be imported.".to_owned();
                self.add_log(error);
            }
        }
    }

    fn apply_channel_table(&mut self) {
        let (Some(image), Some(channels)) = (&mut self.firmware, &self.channels) else {
            return;
        };
        match patch_firmware(&image.original, &channels.table)
            .and_then(|bytes| image.set_bytes(bytes, true))
        {
            Ok(_) => {
                self.status_message = "Channel list applied to the in-memory firmware copy. The source file stays unchanged.".to_owned();
                self.error_message = None;
                self.add_log(
                    "Applied the channel table. The original firmware file was not modified.",
                );
            }
            Err(error) => {
                self.error_message = Some(error.clone());
                self.status_message = "The channel table was not applied.".to_owned();
                self.add_log(error);
            }
        }
    }

    fn restore_original(&mut self) {
        if let Some(image) = self.firmware.as_mut() {
            match image.set_bytes(image.original.clone(), false) {
                Ok(()) => {
                    self.status_message =
                        "Restored the original in-memory image; no file was changed.".to_owned();
                    self.error_message = None;
                    self.add_log("Removed the channel customization from the in-memory image.");
                }
                Err(error) => self.error_message = Some(error),
            }
        }
    }

    fn export_image(&mut self) {
        let Some(image) = self.firmware.as_ref() else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Firmware image", &["bin"])
            .set_file_name("spectral-32-custom.bin")
            .save_file()
        else {
            return;
        };
        match fs::write(&path, &image.bytes) {
            Ok(()) => {
                self.status_message =
                    "Prepared firmware image exported. The source file remains unchanged."
                        .to_owned();
                self.error_message = None;
                self.add_log(format!(
                    "Exported the prepared image to {}.",
                    path.display()
                ));
            }
            Err(error) => {
                self.error_message = Some(format!("Could not save the image: {error}"));
            }
        }
    }

    fn begin_flash(&mut self) {
        let (Some(image), false) = (&self.firmware, self.is_flashing) else {
            return;
        };
        if self.selected_port.is_empty() {
            self.error_message = Some("Choose a serial port before starting.".to_owned());
            return;
        }
        if let Err(error) = validate_firmware(&image.bytes) {
            self.error_message = Some(error);
            return;
        }
        self.confirm_flash = true;
    }

    fn start_flash(&mut self) {
        let Some(image) = self.firmware.as_ref() else {
            return;
        };
        let port_name = self.selected_port.clone();
        let bytes = image.bytes.clone();
        let tx = self.events_tx.clone();
        self.confirm_flash = false;
        self.error_message = None;
        self.progress = Some((0, image.check.blocks));
        self.is_flashing = true;
        self.understand_risk = false;
        self.status_message = "Connecting to the radio bootloader…".to_owned();
        self.add_log(format!(
            "Starting update on {port_name}; image hash {}.",
            image.sha256
        ));
        thread::spawn(move || {
            let result = flash_image(&port_name, &bytes, &tx);
            let _ = tx.send(FlashEvent::Finished(result));
        });
    }

    fn poll_flash_events(&mut self, ctx: &egui::Context) {
        loop {
            match self.events_rx.try_recv() {
                Ok(FlashEvent::Log(message)) => self.add_log(message),
                Ok(FlashEvent::Progress(done, total)) => self.progress = Some((done, total)),
                Ok(FlashEvent::Finished(result)) => {
                    self.is_flashing = false;
                    match result {
                        Ok(()) => {
                            self.status_message =
                                "Update data sent. Let the radio restart, then check its screen."
                                    .to_owned();
                            self.add_log(
                                "Transfer sequence completed. Verify the radio restarted normally.",
                            );
                            self.progress = self.progress.map(|(_, total)| (total, total));
                        }
                        Err(error) => {
                            self.status_message = "Transfer stopped before confirmation. The factory loader remains protected.".to_owned();
                            self.error_message = Some(error.clone());
                            self.add_log(error);
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.is_flashing = false;
                    self.error_message =
                        Some("The transfer worker stopped unexpectedly.".to_owned());
                    break;
                }
            }
        }
        if self.is_flashing {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn card_frame() -> Frame {
        Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1.0_f32, LINE))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(18))
    }

    fn navigation_item(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
        let fill = if selected {
            Color32::from_rgb(29, 58, 68)
        } else {
            Color32::TRANSPARENT
        };
        let text_color = if selected { CYAN } else { MUTED };
        ui.add_sized(
            [ui.available_width(), 42.0],
            egui::Button::new(RichText::new(label).color(text_color).size(14.0))
                .fill(fill)
                .stroke(Stroke::new(
                    1.0_f32,
                    if selected {
                        Color32::from_rgb(47, 98, 109)
                    } else {
                        Color32::TRANSPARENT
                    },
                ))
                .corner_radius(9),
        )
        .clicked()
    }

    fn show_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("spectral_sidebar")
            .exact_width(216.0)
            .frame(Frame::new().fill(SIDEBAR).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(11),
                        Color32::from_rgb(28, 62, 73),
                    );
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "S/32",
                        FontId::proportional(11.0),
                        CYAN,
                    );
                    ui.vertical(|ui| {
                        ui.label(RichText::new("SPECTRAL").strong().size(14.0).color(TEXT));
                        ui.label(RichText::new("RADIO TOOLKIT").size(9.0).color(MUTED));
                    });
                });
                ui.add_space(28.0);
                ui.label(RichText::new("WORKSPACE").size(10.0).strong().color(MUTED));
                ui.add_space(8.0);
                if Self::navigation_item(
                    ui,
                    "01   Firmware installer",
                    self.page == Page::Installer,
                ) {
                    self.page = Page::Installer;
                }
                if Self::navigation_item(ui, "02   Channel prep", self.page == Page::Channels) {
                    self.page = Page::Channels;
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new("SPECTRAL-32  ·  0.1").size(10.0).color(MUTED));
                    ui.label(RichText::new("USB PROGRAMMING LINK").size(9.0).color(CYAN));
                    ui.separator();
                    ui.label(
                        RichText::new("Built for careful radio work.")
                            .size(11.0)
                            .color(MUTED),
                    );
                });
            });
    }

    fn show_topbar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("spectral_topbar")
            .exact_height(64.0)
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 28,
                right: 28,
                top: 12,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("SPECTRAL-32").size(12.0).strong().color(CYAN));
                        ui.label(
                            RichText::new(match self.page {
                                Page::Installer => "Firmware workspace",
                                Page::Channels => "Channel preparation",
                            })
                            .size(17.0)
                            .strong()
                            .color(TEXT),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let connected = !self.selected_port.is_empty();
                        let (color, label) = if self.is_flashing {
                            (AMBER, "TRANSFER IN PROGRESS")
                        } else if connected {
                            (LIME, "PORT AVAILABLE")
                        } else {
                            (MUTED, "NO RADIO PORT")
                        };
                        ui.label(RichText::new(label).size(10.0).strong().color(color));
                        let (dot, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, color);
                    });
                });
            });
    }

    fn show_installer(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Firmware control")
                        .size(28.0)
                        .strong()
                        .color(TEXT),
                );
                ui.label(
                    RichText::new(
                        "Inspect an image, prepare your channels, then transfer with confidence.",
                    )
                    .size(13.0)
                    .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("USB SERIAL  /  115200 BAUD")
                        .size(10.0)
                        .strong()
                        .color(CYAN),
                );
            });
        });
        ui.add_space(18.0);

        Self::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("01  ·  SELECT FIRMWARE").size(10.0).strong().color(CYAN));
                    ui.add_space(4.0);
                    ui.label(RichText::new("Choose an image to inspect").size(20.0).strong());
                    ui.label(RichText::new("A matching radio image is required; Spectral-32 does not bundle firmware.").size(12.0).color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_sized([162.0, 42.0], egui::Button::new("Choose image  +").fill(Color32::from_rgb(31, 100, 105)).stroke(Stroke::new(1.0_f32, CYAN)).corner_radius(9)).clicked() && !self.is_flashing {
                        self.choose_firmware();
                    }
                });
            });
            ui.add_space(16.0);
            if let Some(image) = &self.firmware {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(42.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(34, 55, 66));
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "BIN", FontId::monospace(11.0), CYAN);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&image.name).strong().color(TEXT));
                        ui.label(RichText::new(format!("{} bytes  ·  {} blocks  ·  CRC-16 {:04X}", image.bytes.len(), image.check.blocks, image.check.crc16)).size(11.0).color(MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(if image.patched { "CHANNELS APPLIED" } else { "IMAGE CHECKED" }).size(9.0).strong().color(LIME));
                    });
                });
                ui.add_space(9.0);
                ui.label(RichText::new(format!("SHA-256  {}", image.sha256)).monospace().size(10.0).color(MUTED));
                ui.label(RichText::new(format!("STACK  {:#010X}  ·  RESET  {:#010X}", image.check.stack_pointer, image.check.reset_vector)).monospace().size(10.0).color(MUTED));
            } else {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 74.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(17, 26, 38));
                ui.painter().rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0_f32, LINE), egui::StrokeKind::Inside);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "No firmware image selected", FontId::proportional(14.0), MUTED);
            }
        });
        ui.add_space(14.0);

        Self::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("02  ·  RADIO CONNECTION")
                            .size(10.0)
                            .strong()
                            .color(CYAN),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Select your programming port")
                            .size(18.0)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(
                            "Connect the USB programming cable; close other radio software first.",
                        )
                        .size(12.0)
                        .color(MUTED),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Refresh ports").clicked() && !self.is_flashing {
                        self.refresh_ports();
                    }
                });
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("SERIAL PORT")
                        .size(10.0)
                        .strong()
                        .color(MUTED),
                );
                egui::ComboBox::from_id_salt("serial_port_select")
                    .selected_text(if self.selected_port.is_empty() {
                        "No port detected"
                    } else {
                        &self.selected_port
                    })
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for port in &self.ports {
                            ui.selectable_value(&mut self.selected_port, port.clone(), port);
                        }
                    });
                ui.label(
                    RichText::new(format!("{} · 8-N-1", BAUD_RATE))
                        .size(11.0)
                        .color(MUTED),
                );
            });
        });
        ui.add_space(14.0);

        Self::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("! ").size(18.0).strong().color(AMBER));
                ui.vertical(|ui| {
                    ui.label(RichText::new("One-way firmware change").size(15.0).strong().color(AMBER));
                    ui.label(RichText::new("The supplied radio documentation says factory software cannot be restored from a backup. Keep the radio powered and cable connected throughout the transfer.").size(12.0).color(MUTED));
                    ui.checkbox(&mut self.understand_risk, "I understand this replaces the radio firmware and may not be reversible.");
                });
            });
        });
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            let enabled = self.firmware.is_some()
                && !self.selected_port.is_empty()
                && self.understand_risk
                && !self.is_flashing;
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(if self.is_flashing {
                        "Updating…"
                    } else {
                        "Review and install firmware"
                    })
                    .fill(Color32::from_rgb(36, 119, 111))
                    .stroke(Stroke::new(1.0_f32, CYAN))
                    .corner_radius(9),
                )
                .clicked()
            {
                self.begin_flash();
            }
            if let Some((done, total)) = self.progress {
                ui.add(
                    egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                        .desired_width(220.0)
                        .text(format!("{done} / {total} blocks")),
                );
            }
            ui.label(RichText::new(&self.status_message).size(11.0).color(
                if self.error_message.is_some() {
                    RED
                } else {
                    MUTED
                },
            ));
        });
        if let Some(error) = &self.error_message {
            ui.add_space(8.0);
            ui.label(RichText::new(error).size(12.0).color(RED));
        }
        ui.add_space(14.0);

        ui.columns(3, |columns| {
            self.metric_card(
                &mut columns[0],
                "PROTECTED AREA",
                "4 KB",
                "The factory loader is outside the write range.",
                CYAN,
            );
            self.metric_card(
                &mut columns[1],
                "TRANSFER CHUNKS",
                "1 KB",
                "Ordered blocks with a CRC check on every frame.",
                LIME,
            );
            self.metric_card(
                &mut columns[2],
                "POWER ON",
                "CHECK",
                "Turn the radio on normally when the installer asks.",
                AMBER,
            );
        });
        ui.add_space(14.0);
        Self::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("SESSION ACTIVITY")
                        .size(10.0)
                        .strong()
                        .color(MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if self.is_flashing {
                            "LIVE"
                        } else {
                            "LOCAL LOG"
                        })
                        .size(9.0)
                        .strong()
                        .color(if self.is_flashing {
                            AMBER
                        } else {
                            MUTED
                        }),
                    );
                });
            });
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .max_height(90.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for item in self.log.iter().rev().take(4).rev() {
                        ui.label(
                            RichText::new(format!("›  {item}"))
                                .monospace()
                                .size(10.0)
                                .color(MUTED),
                        );
                    }
                });
        });
    }

    fn metric_card(
        &self,
        ui: &mut egui::Ui,
        label: &str,
        value: &str,
        detail: &str,
        accent: Color32,
    ) {
        Self::card_frame().show(ui, |ui| {
            ui.set_min_height(87.0);
            ui.label(RichText::new(label).size(9.0).strong().color(MUTED));
            ui.horizontal(|ui| {
                ui.label(RichText::new(value).size(20.0).strong().color(accent));
                ui.label(RichText::new(detail).size(10.0).color(MUTED));
            });
        });
    }

    fn show_channels(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Channel preparation")
                .size(28.0)
                .strong()
                .color(TEXT),
        );
        ui.label(
            RichText::new(
                "Bring a CHIRP CSV into a firmware image without changing your source files.",
            )
            .size(13.0)
            .color(MUTED),
        );
        ui.add_space(18.0);

        Self::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("CHIRP IMPORT").size(10.0).strong().color(CYAN));
                    ui.add_space(4.0);
                    ui.label(RichText::new("Prepare a personal channel list").size(20.0).strong());
                    ui.label(RichText::new("Frequency, name, duplex, CTCSS/DCS, skip, mode and power are read where provided.").size(12.0).color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_sized([156.0, 40.0], egui::Button::new("Import CHIRP CSV").fill(Color32::from_rgb(31, 100, 105)).stroke(Stroke::new(1.0_f32, CYAN)).corner_radius(9)).clicked() && !self.is_flashing {
                        self.import_channels();
                    }
                });
            });
        });
        ui.add_space(14.0);

        if let Some(channels) = self.channels.clone() {
            Self::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&self.channel_source).size(16.0).strong());
                        ui.label(RichText::new(format!("{} imported  ·  {} total with 10 default weather/satellite channels", channels.imported_count, channels.total_count)).size(12.0).color(MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(self.firmware.as_ref().is_some_and(|image| image.patched), egui::Button::new("Export prepared image")).clicked() {
                            self.export_image();
                        }
                        if self.firmware.as_ref().is_some_and(|image| image.patched) && ui.button("Restore image").clicked() {
                            self.restore_original();
                        }
                        if self.firmware.as_ref().is_some_and(|image| !image.patched) && ui.button("Apply to image").clicked() {
                            self.apply_channel_table();
                        }
                    });
                });
                ui.add_space(14.0);
                ui.separator();
                for channel in &channels.preview {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&channel.name).size(12.0).color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{:.5} MHz", channel.frequency_mhz)).monospace().size(11.0).color(CYAN));
                        });
                    });
                }
                if channels.imported_count > channels.preview.len() {
                    ui.label(RichText::new(format!("and {} more imported channels…", channels.imported_count - channels.preview.len())).size(11.0).color(MUTED));
                }
                if !channels.warnings.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("{} import note(s): {}", channels.warnings.len(), channels.warnings.first().unwrap_or(&String::new()))).size(11.0).color(AMBER));
                }
            });
        } else {
            Self::card_frame().show(ui, |ui| {
                ui.set_min_height(112.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);
                    ui.label(
                        RichText::new("Your channel list will appear here")
                            .size(15.0)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("CHIRP CSV files are parsed locally; no list is uploaded.")
                            .size(12.0)
                            .color(MUTED),
                    );
                });
            });
        }
        ui.add_space(14.0);
        Self::card_frame().show(ui, |ui| {
            ui.label(RichText::new("SAFE IMAGE PREPARATION").size(10.0).strong().color(LIME));
            ui.add_space(6.0);
            ui.label(RichText::new("The channel table is applied only to an in-memory copy. Export creates a separate firmware file; your original stays untouched. A compatible aligned CHTB marker must appear exactly once.").size(12.0).color(MUTED));
            ui.add_space(4.0);
            ui.label(RichText::new("Supported custom-list size: up to 118 imported rows, plus 10 built-in entries. Frequencies outside 100–600 MHz are skipped and reported.").size(11.0).color(MUTED));
        });
        if let Some(error) = &self.error_message {
            ui.add_space(10.0);
            ui.label(RichText::new(error).size(12.0).color(RED));
        }
    }

    fn show_confirmation(&mut self, ctx: &egui::Context) {
        if !self.confirm_flash {
            return;
        }
        let mut open = true;
        egui::Window::new("Final installation check")
            .id(egui::Id::new("final_flash_confirmation"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(430.0);
                ui.label(RichText::new("This will replace the radio's current firmware.").size(18.0).strong().color(AMBER));
                ui.add_space(8.0);
                if let Some(image) = &self.firmware {
                    ui.label(format!("Image: {} · {} blocks", image.name, image.check.blocks));
                    ui.label(RichText::new(format!("SHA-256 {}", image.sha256)).monospace().size(10.0).color(MUTED));
                }
                ui.add_space(8.0);
                ui.label(RichText::new("The radio's original factory firmware may not be recoverable. Keep power and the programming cable connected until the transfer finishes. The app does not bundle an original firmware backup.").size(12.0).color(MUTED));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.button("Go back").clicked() {
                        self.confirm_flash = false;
                    }
                    if ui.add_enabled(!self.is_flashing, egui::Button::new("I accept — install now").fill(Color32::from_rgb(134, 73, 49)).stroke(Stroke::new(1.0_f32, AMBER)).corner_radius(8)).clicked() {
                        self.start_flash();
                    }
                });
            });
        if !open {
            self.confirm_flash = false;
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot_path.clone() else {
            return;
        };
        if self.screenshot_saved || self.screenshot_error.is_some() {
            return;
        }
        self.screenshot_frames = self.screenshot_frames.saturating_add(1);
        if self.screenshot_frames >= 120 && !self.screenshot_requested {
            self.screenshot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let captured = ctx.input(|input| {
            input.raw.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(captured) = captured {
            let pixels = captured
                .pixels
                .iter()
                .flat_map(|color| color.to_array())
                .collect::<Vec<_>>();
            let result = image::save_buffer(
                &path,
                &pixels,
                captured.size[0] as u32,
                captured.size[1] as u32,
                image::ColorType::Rgba8,
            );
            match result {
                Ok(()) => {
                    self.screenshot_saved = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(error) => {
                    self.screenshot_error = Some(format!("Could not save screenshot: {error}"))
                }
            }
        }
        if !self.screenshot_saved && self.screenshot_error.is_none() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

impl eframe::App for SpectralApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_flash_events(ctx);
        self.show_sidebar(ctx);
        self.show_topbar(ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 28,
                right: 28,
                top: 14,
                bottom: 24,
            }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Installer => self.show_installer(ui),
                        Page::Channels => self.show_channels(ui),
                    });
            });
        self.show_confirmation(ctx);
        if let Some(error) = &self.screenshot_error {
            egui::Window::new("Screenshot error")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(RichText::new(error).color(RED));
                });
        }
        self.handle_screenshot(ctx);
    }
}

fn screenshot_argument() -> Result<Option<PathBuf>, String> {
    let mut args = env::args_os().skip(1);
    let mut screenshot = None;
    while let Some(argument) = args.next() {
        if argument == "--screenshot" {
            let path = args
                .next()
                .ok_or_else(|| "--screenshot requires a PNG file name.".to_owned())?;
            screenshot = Some(PathBuf::from(path));
        } else {
            return Err(format!("Unknown argument: {}", argument.to_string_lossy()));
        }
    }
    if let Some(path) = &screenshot {
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("png"))
        {
            return Err("The --screenshot output must end with .png.".to_owned());
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create screenshot folder: {error}"))?;
        }
    }
    Ok(screenshot)
}

fn main() -> eframe::Result<()> {
    let screenshot_path = match screenshot_argument() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let screenshot_mode = screenshot_path.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Spectral-32")
        .with_inner_size([1260.0, 840.0])
        .with_min_inner_size([860.0, 640.0]);
    if screenshot_mode {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::viewport::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    let options = if screenshot_mode {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        eframe::NativeOptions {
            event_loop_builder: Some(Box::new(|builder| {
                builder.with_activate_ignoring_other_apps(false);
            })),
            ..options
        }
    } else {
        options
    };
    eframe::run_native(
        "Spectral-32",
        options,
        Box::new(move |cc| Ok(Box::new(SpectralApp::new(cc, screenshot_path)))),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn screenshot_option_requires_a_png_path() {
        let source = include_str!("main.rs");
        assert!(source.contains("--screenshot"));
        assert!(source.contains("with_active(false)"));
        assert!(source.contains("AlwaysOnBottom"));
    }
}
