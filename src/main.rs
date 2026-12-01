#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod native_windows;
mod sheets;
mod state;
mod stopwatch;
mod updater;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, CursorIcon, Direction, Frame, Layout, Margin,
    RichText, Stroke, Vec2, ViewportCommand, WindowLevel, viewport::ResizeDirection,
};

use sheets::{APPS_SCRIPT_SOURCE, SendReceipt, SheetsConfig, StopwatchSnapshot};
use state::AppState;
use stopwatch::Stopwatch;
use updater::{InstallError, Release, UpdateState};

const APP_NAME: &str = "Stopwatch";
const CURRENT_RELEASE: &str = match option_env!("STOPWATCH_RELEASE_TAG") {
    Some(tag) => tag,
    None => "development",
};
const UPDATE_REPOSITORY: Option<&str> = option_env!("STOPWATCH_UPDATE_REPOSITORY");
const BACKGROUND: Color32 = Color32::from_rgb(21, 32, 52);
const PANEL: Color32 = Color32::from_rgb(31, 47, 72);
const PANEL_LIGHT: Color32 = Color32::from_rgb(43, 62, 91);
const ACCENT: Color32 = Color32::from_rgb(145, 184, 220);
const TEXT: Color32 = Color32::from_rgb(235, 241, 249);
const MUTED_TEXT: Color32 = Color32::from_rgb(215, 225, 238);
const SUCCESS_TEXT: Color32 = Color32::from_rgb(134, 214, 165);
const ERROR_TEXT: Color32 = Color32::from_rgb(244, 143, 143);
const PINNED_DEFAULT_SIZE: [f32; 2] = [208.0, 118.0];
const PINNED_MIN_SIZE: [f32; 2] = [176.0, 100.0];
const PINNED_MAX_SIZE: [f32; 2] = [560.0, 340.0];
const PINNED_RESIZE_CORNER_HIT: f32 = 14.0;
const PINNED_SIZE_SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
const BORDER_STROKE_COLOR: Color32 = Color32::from_rgb(73, 98, 130);
const CHROME_STROKE_COLOR: Color32 = Color32::from_rgb(63, 86, 116);
const UNPINNED_SIZE: [f32; 2] = [560.0, 520.0];
const TIMER_REFRESH_INTERVAL: Duration = Duration::from_millis(47);
const PINNED_TIMER_REFRESH_INTERVAL: Duration = Duration::from_millis(63);
const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_millis(500);

fn clamp_pinned_size(size: [f32; 2]) -> [f32; 2] {
    if !size[0].is_finite() || !size[1].is_finite() {
        return PINNED_DEFAULT_SIZE;
    }
    [
        size[0].clamp(PINNED_MIN_SIZE[0], PINNED_MAX_SIZE[0]).round(),
        size[1].clamp(PINNED_MIN_SIZE[1], PINNED_MAX_SIZE[1]).round(),
    ]
}

fn resolved_pinned_size(saved: Option<[u32; 2]>) -> [f32; 2] {
    match saved {
        Some([w, h]) => clamp_pinned_size([w as f32, h as f32]),
        None => PINNED_DEFAULT_SIZE,
    }
}

struct PinnedLayout {
    margin: f32,
    corner_radius: u8,
    inner_w: f32,
    chrome_btn_w: f32,
    chrome_btn_h: f32,
    chrome_icon_size: f32,
    chrome_spacing: f32,
    chrome_radius: u8,
    status_font_size: f32,
    controls_h: f32,
    controls_spacing: f32,
    controls_radius: u8,
    start_w: f32,
    reset_w: f32,
    sheet_w: f32,
    controls_icon_size: f32,
    sheet_font_size: f32,
    middle_h: f32,
    timer_font_size: f32,
}

impl PinnedLayout {
    fn from_size(size: Vec2) -> Self {
        let scale = (size.x / PINNED_DEFAULT_SIZE[0])
            .min(size.y / PINNED_DEFAULT_SIZE[1])
            .clamp(0.75, 2.5);
        let margin = (9.0 * scale).clamp(8.0, 18.0).round();
        let corner_radius = (14.0 * scale).clamp(12.0, 22.0).round() as u8;
        let inner_w = (size.x - 2.0 * margin).max(1.0);
        let inner_h = (size.y - 2.0 * margin).max(1.0);
        let chrome_btn_w = (24.0 * scale).clamp(21.0, 38.0).round();
        let chrome_btn_h = (22.0 * scale).clamp(19.0, 34.0).round();
        let chrome_icon_size = (11.5 * scale).clamp(10.0, 18.0);
        let chrome_spacing = (4.0 * scale).clamp(3.0, 8.0).round();
        let chrome_radius = (6.0 * scale).clamp(5.0, 10.0).round() as u8;
        let status_font_size = (11.5 * scale).clamp(10.5, 16.0);
        let controls_h = (30.0 * scale).clamp(24.0, 54.0).round();
        let controls_spacing = (6.0 * scale).clamp(4.0, 12.0).round();
        let controls_radius = (9.0 * scale).clamp(7.0, 14.0).round() as u8;
        let avail_btns_w = (inner_w - 2.0 * controls_spacing).max(60.0);
        let sheet_w = (avail_btns_w * 0.40).round();
        let reset_w = (avail_btns_w * 0.25).round();
        let start_w = (avail_btns_w - sheet_w - reset_w).max(20.0);
        let controls_icon_size = (controls_h * 0.48).clamp(12.0, 24.0);
        let sheet_font_size = (controls_h * 0.40).min(sheet_w / 5.0).clamp(10.5, 18.0);
        let middle_h = (inner_h - chrome_btn_h - controls_h).max(16.0);
        let timer_font_size = (inner_w / 7.0).min(middle_h * 0.62).clamp(16.0, 72.0);

        Self {
            margin,
            corner_radius,
            inner_w,
            chrome_btn_w,
            chrome_btn_h,
            chrome_icon_size,
            chrome_spacing,
            chrome_radius,
            status_font_size,
            controls_h,
            controls_spacing,
            controls_radius,
            start_w,
            reset_w,
            sheet_w,
            controls_icon_size,
            sheet_font_size,
            middle_h,
            timer_font_size,
        }
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok()
}

fn build_viewport(pinned: bool, pinned_size: [f32; 2]) -> egui::ViewportBuilder {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_transparent(true);
    if pinned {
        let size = clamp_pinned_size(pinned_size);
        viewport = viewport
            .with_inner_size(size)
            .with_min_inner_size(PINNED_MIN_SIZE)
            .with_max_inner_size(PINNED_MAX_SIZE)
            .with_resizable(true)
            .with_decorations(false)
            .with_always_on_top();
    } else {
        viewport = viewport
            .with_inner_size(UNPINNED_SIZE)
            .with_min_inner_size([400.0, 300.0])
            .with_resizable(true);
    }
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    viewport
}

fn main() -> eframe::Result<()> {
    let initial_state = state::load_state().unwrap_or_default();
    let initial_pinned_size = resolved_pinned_size(initial_state.pinned_size);
    let state_path = state::state_path().ok();
    let viewport = build_viewport(initial_state.pinned, initial_pinned_size);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|creation_context| {
            native_windows::apply_window_icon(creation_context);
            StopwatchApp::apply_theme(&creation_context.egui_ctx);
            Ok(Box::new(StopwatchApp::new(initial_state, state_path)))
        }),
    )
}

enum SheetsActionResult {
    Recorded(SendReceipt),
    Tested(SendReceipt),
}

#[derive(Default)]
enum SheetsStatus {
    #[default]
    Idle,
    Sending(u64),
    Testing,
    Sent(SendReceipt),
    Connected(SendReceipt),
    Failed(String),
}

struct StopwatchApp {
    stopwatch: Stopwatch,
    pinned: bool,
    pinned_size: [f32; 2],
    state_path: Option<PathBuf>,
    release: Option<Release>,
    update_state: UpdateState,
    update_rx: Option<mpsc::Receiver<Result<Release, String>>>,
    install_rx: Option<mpsc::Receiver<Result<(), InstallError>>>,
    launch_update_checked: bool,
    pending_pin_position_frames: u8,
    pending_pinned_size_frames: u8,
    pinned_size_dirty: bool,
    last_pinned_resize_at: Option<Instant>,
    background_drag_eligible: bool,
    background_drag_started: bool,
    sheets_config: SheetsConfig,
    sheets_url_draft: String,
    sheets_secret_draft: String,
    show_sheets_settings: bool,
    show_sheets_secret: bool,
    sheets_status: SheetsStatus,
    sheets_rx: Option<mpsc::Receiver<Result<SheetsActionResult, String>>>,
    sheets_feedback: Option<String>,
}

impl Default for StopwatchApp {
    fn default() -> Self {
        Self {
            stopwatch: Stopwatch::new(),
            pinned: false,
            pinned_size: PINNED_DEFAULT_SIZE,
            state_path: None,
            release: None,
            update_state: UpdateState::Idle,
            update_rx: None,
            install_rx: None,
            launch_update_checked: false,
            pending_pin_position_frames: 0,
            pending_pinned_size_frames: 0,
            pinned_size_dirty: false,
            last_pinned_resize_at: None,
            background_drag_eligible: false,
            background_drag_started: false,
            sheets_config: SheetsConfig::default(),
            sheets_url_draft: String::new(),
            sheets_secret_draft: String::new(),
            show_sheets_settings: false,
            show_sheets_secret: false,
            sheets_status: SheetsStatus::Idle,
            sheets_rx: None,
            sheets_feedback: None,
        }
    }
}

impl StopwatchApp {
    fn from_state(initial_state: AppState, state_path: Option<PathBuf>) -> Self {
        Self {
            stopwatch: Stopwatch::from_elapsed(initial_state.elapsed()),
            pinned: initial_state.pinned,
            pinned_size: resolved_pinned_size(initial_state.pinned_size),
            pending_pin_position_frames: if initial_state.pinned { 3 } else { 0 },
            state_path,
            ..Self::default()
        }
    }

    fn new(initial_state: AppState, state_path: Option<PathBuf>) -> Self {
        let mut app = Self::from_state(initial_state, state_path);
        match sheets::load_config() {
            Ok(config) => {
                app.sheets_url_draft = config.webhook_url.clone();
                app.sheets_secret_draft = config.secret.clone();
                app.sheets_config = config;
            }
            Err(error) => {
                app.sheets_status = SheetsStatus::Failed(error);
            }
        }
        app
    }

    fn current_state(&self) -> AppState {
        let [w, h] = clamp_pinned_size(self.pinned_size);
        AppState::capture(
            self.stopwatch.elapsed(),
            self.pinned,
            Some([w.round() as u32, h.round() as u32]),
        )
    }

    fn save_state(&self) {
        if let Some(path) = &self.state_path {
            let _ = state::save_state_to(path, &self.current_state());
        }
    }

    fn sync_pinned_size(&mut self, ctx: &egui::Context) {
        if !self.pinned {
            return;
        }
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let size = ctx.screen_rect().size();
        if minimized || size.x < 50.0 || size.y < 50.0 {
            return;
        }
        if self.pending_pinned_size_frames > 0 {
            if (size.x - self.pinned_size[0]).abs() <= 2.0
                && (size.y - self.pinned_size[1]).abs() <= 2.0
            {
                self.pending_pinned_size_frames = 0;
            } else {
                self.pending_pinned_size_frames -= 1;
            }
            return;
        }

        let clamped = clamp_pinned_size([size.x, size.y]);
        if (clamped[0] - self.pinned_size[0]).abs() >= 1.0
            || (clamped[1] - self.pinned_size[1]).abs() >= 1.0
        {
            self.pinned_size = clamped;
            self.pinned_size_dirty = true;
            self.last_pinned_resize_at = Some(Instant::now());
        }

        if self.pinned_size_dirty {
            let primary_down = ctx.input(|i| i.pointer.button_down(egui::PointerButton::Primary));
            if !primary_down
                && self
                    .last_pinned_resize_at
                    .is_none_or(|t| t.elapsed() >= PINNED_SIZE_SAVE_DEBOUNCE)
            {
                self.save_state();
                self.pinned_size_dirty = false;
                self.last_pinned_resize_at = None;
            } else {
                ctx.request_repaint_after(PINNED_SIZE_SAVE_DEBOUNCE);
            }
        }
    }
    fn apply_theme(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.override_text_color = Some(TEXT);
        visuals.window_fill = BACKGROUND;
        visuals.panel_fill = BACKGROUND;
        visuals.extreme_bg_color = PANEL_LIGHT;
        visuals.faint_bg_color = PANEL_LIGHT;
        visuals.selection.bg_fill = ACCENT;
        visuals.selection.stroke = Stroke::new(1.5_f32, TEXT);
        visuals.widgets.noninteractive.bg_fill = PANEL;
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);
        visuals.widgets.inactive.bg_fill = PANEL_LIGHT;
        visuals.widgets.inactive.weak_bg_fill = PANEL;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(57, 82, 116);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(57, 82, 116);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
        visuals.widgets.active.bg_fill = Color32::from_rgb(112, 151, 190);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
        visuals.widgets.active.corner_radius = CornerRadius::same(6);
        visuals.widgets.open.bg_fill = PANEL_LIGHT;
        visuals.widgets.open.corner_radius = CornerRadius::same(6);
        ctx.set_visuals(visuals);
        ctx.style_mut(|style| {
            style.interaction.selectable_labels = false;
        });
    }

    fn toggle_pinned(&mut self, ctx: &egui::Context) {
        if self.pinned && self.pinned_size_dirty {
            self.save_state();
            self.pinned_size_dirty = false;
            self.last_pinned_resize_at = None;
        }
        self.pinned = !self.pinned;
        let level = if self.pinned {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(!self.pinned));
        ctx.send_viewport_cmd(ViewportCommand::Resizable(true));

        if self.pinned {
            let [width, height] = clamp_pinned_size(self.pinned_size);
            self.pinned_size = [width, height];
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::from(PINNED_MIN_SIZE)));
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(Vec2::from(PINNED_MAX_SIZE)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(width, height)));
            self.pending_pin_position_frames = 3;
            self.pending_pinned_size_frames = 6;
        } else {
            let monitor_size = ctx
                .input(|input| input.viewport().monitor_size)
                .unwrap_or(Vec2::new(4096.0, 2160.0));
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(monitor_size));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(400.0, 300.0)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::from(UNPINNED_SIZE)));
            self.pending_pin_position_frames = 0;
            self.pending_pinned_size_frames = 0;
        }
    }

    fn position_pinned_window(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.pending_pin_position_frames == 0 || !self.pinned {
            return;
        }

        let (monitor_size, outer_width) = ctx.input(|input| {
            (
                input.viewport().monitor_size,
                input
                    .viewport()
                    .outer_rect
                    .map_or(self.pinned_size[0], |rect| rect.width()),
            )
        });
        if let Some(monitor_size) = monitor_size {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                (monitor_size.x - outer_width - 16.0).max(0.0),
                16.0,
            )));
        }
        if self.pinned {
            native_windows::position_top_right(frame);
        }
        self.pending_pin_position_frames -= 1;
        ctx.request_repaint();
    }

    fn check_for_updates(&mut self, ctx: &egui::Context) {
        if self.update_rx.is_some() {
            return;
        }

        if CURRENT_RELEASE == "development" {
            self.update_state = UpdateState::Unavailable;
            return;
        }

        let Some(repository) = UPDATE_REPOSITORY else {
            self.update_state = UpdateState::Unavailable;
            return;
        };

        self.update_state = UpdateState::Checking;
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let repository = repository.to_owned();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(updater::fetch_latest_release(&repository));
            repaint_ctx.request_repaint();
        });
        ctx.request_repaint();
    }

    fn handle_background_work(&mut self, ctx: &egui::Context) {
        match self.update_rx.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(result)) => {
                self.update_rx = None;
                match result {
                    Ok(release) if release.tag_name != CURRENT_RELEASE => {
                        self.release = Some(release);
                        self.update_state = UpdateState::Available;
                    }
                    Ok(_) => {
                        self.release = None;
                        self.update_state = UpdateState::Current;
                    }
                    Err(message) => self.update_state = UpdateState::Failed(message),
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.update_rx = None;
                self.update_state =
                    UpdateState::Failed("Update check stopped unexpectedly.".to_owned());
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }

        match self.install_rx.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(Ok(()))) => {
                self.install_rx = None;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Some(Ok(Err(error))) => {
                self.install_rx = None;
                self.update_state = UpdateState::Failed(error.to_string());
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.install_rx = None;
                self.update_state =
                    UpdateState::Failed("Update install stopped unexpectedly.".to_owned());
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }

        match self.sheets_rx.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(Ok(SheetsActionResult::Recorded(receipt)))) => {
                self.sheets_rx = None;
                self.sheets_status = SheetsStatus::Sent(receipt);
            }
            Some(Ok(Ok(SheetsActionResult::Tested(receipt)))) => {
                self.sheets_rx = None;
                self.sheets_status = SheetsStatus::Connected(receipt);
            }
            Some(Ok(Err(message))) => {
                self.sheets_rx = None;
                self.sheets_status = SheetsStatus::Failed(message);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.sheets_rx = None;
                self.sheets_status =
                    SheetsStatus::Failed("Google Sheets request stopped unexpectedly.".to_owned());
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }

        if !self.launch_update_checked {
            self.launch_update_checked = true;
            self.check_for_updates(ctx);
        }
    }

    fn send_current_time_to_sheets(&mut self, ctx: &egui::Context) {
        if self.sheets_rx.is_some() {
            return;
        }
        if !self.sheets_config.is_configured() {
            if self.pinned {
                self.toggle_pinned(ctx);
            }
            self.show_sheets_settings = true;
            return;
        }

        let elapsed = self.stopwatch.elapsed();
        if elapsed.is_zero() {
            return;
        }

        let snapshot = StopwatchSnapshot::capture(elapsed);
        self.sheets_status = SheetsStatus::Sending(sheets::rounded_minutes(elapsed));
        let config = self.sheets_config.clone();
        let (tx, rx) = mpsc::channel();
        self.sheets_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = sheets::send_snapshot(&config, snapshot).map(SheetsActionResult::Recorded);
            let _ = tx.send(result);
            repaint_ctx.request_repaint();
        });
        ctx.request_repaint();
    }

    fn test_sheets_connection(&mut self, ctx: &egui::Context) {
        if self.sheets_rx.is_some() {
            return;
        }
        self.sheets_feedback = None;
        let draft = SheetsConfig {
            webhook_url: self.sheets_url_draft.clone(),
            secret: self.sheets_secret_draft.clone(),
        }
        .normalized();
        if let Err(message) = sheets::validate_webhook_url(&draft.webhook_url) {
            self.sheets_status = SheetsStatus::Failed(message);
            return;
        }

        self.sheets_status = SheetsStatus::Testing;
        let (tx, rx) = mpsc::channel();
        self.sheets_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = sheets::test_connection(&draft).map(SheetsActionResult::Tested);
            let _ = tx.send(result);
            repaint_ctx.request_repaint();
        });
        ctx.request_repaint();
    }

    fn save_sheets_settings(&mut self) {
        self.sheets_feedback = None;
        let draft = SheetsConfig {
            webhook_url: self.sheets_url_draft.clone(),
            secret: self.sheets_secret_draft.clone(),
        }
        .normalized();
        if !draft.webhook_url.is_empty()
            && let Err(message) = sheets::validate_webhook_url(&draft.webhook_url)
        {
            self.sheets_status = SheetsStatus::Failed(message);
            return;
        }

        match sheets::save_config(&draft) {
            Ok(()) => {
                let cleared = draft.webhook_url.is_empty();
                self.sheets_url_draft = draft.webhook_url.clone();
                self.sheets_secret_draft = draft.secret.clone();
                self.sheets_config = draft;
                self.sheets_feedback = Some(if cleared {
                    "Cleared Google Sheets settings.".to_owned()
                } else {
                    "Saved Google Sheets settings.".to_owned()
                });
                if matches!(self.sheets_status, SheetsStatus::Failed(_)) {
                    self.sheets_status = SheetsStatus::Idle;
                }
            }
            Err(message) => {
                self.sheets_status = SheetsStatus::Failed(message);
            }
        }
    }

    fn sheets_send_button_spec(&self, compact: bool) -> (&'static str, bool, &'static str) {
        if self.sheets_rx.is_some() {
            let label = if compact { "…" } else { "Sending…" };
            return (label, false, "Sending stopwatch entry to Google Sheets");
        }
        if !self.sheets_config.is_configured() {
            let label = if compact { "Setup" } else { "Setup Sheets" };
            return (
                label,
                true,
                "Configure your Google Apps Script Web App URL",
            );
        }
        let has_elapsed = !self.stopwatch.elapsed().is_zero();
        let label = if compact { "Sheet" } else { "Send to Sheets" };
        let tooltip = if has_elapsed {
            "Log today's date and elapsed time (in minutes) to Google Sheets"
        } else if compact {
            "Send to Sheets (start the stopwatch first)"
        } else {
            "Start the stopwatch first"
        };
        (label, has_elapsed, tooltip)
    }

    fn sheets_status_row(&self, ui: &mut egui::Ui) {
        match &self.sheets_status {
            SheetsStatus::Idle => {}
            SheetsStatus::Sending(minutes) => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!("Sending {minutes} min to Google Sheets…"))
                        .small()
                        .color(MUTED_TEXT),
                );
            }
            SheetsStatus::Testing => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Testing Google Sheets connection…")
                        .small()
                        .color(MUTED_TEXT),
                );
            }
            SheetsStatus::Sent(receipt) => {
                ui.add_space(10.0);
                let text = format_sent_receipt(receipt);
                ui.add(
                    egui::Label::new(RichText::new(text).small().color(SUCCESS_TEXT))
                        .wrap()
                        .selectable(true),
                );
            }
            SheetsStatus::Connected(receipt) => {
                ui.add_space(10.0);
                let text = match receipt.spreadsheet.as_deref() {
                    Some(name) if !name.is_empty() => {
                        format!("Connected to '{name}' (tab: '{}')", receipt.sheet)
                    }
                    _ => format!("Connected (tab: '{}')", receipt.sheet),
                };
                ui.add(
                    egui::Label::new(RichText::new(text).small().color(SUCCESS_TEXT))
                        .wrap()
                        .selectable(true),
                );
            }
            SheetsStatus::Failed(message) => {
                ui.add_space(10.0);
                ui.add(
                    egui::Label::new(RichText::new(message).small().color(ERROR_TEXT))
                        .wrap()
                        .selectable(true),
                );
            }
        }
    }

    fn pinned_sheets_status(&self, ui: &mut egui::Ui, font_size: f32) {
        match &self.sheets_status {
            SheetsStatus::Sent(receipt) => {
                let short_text = match receipt.minutes {
                    Some(minutes) => format!("Saved {minutes}m"),
                    None => "Sent".to_owned(),
                };
                let hover = format_sent_receipt(receipt);
                ui.add(
                    egui::Label::new(RichText::new(short_text).size(font_size).color(SUCCESS_TEXT))
                        .truncate(),
                )
                .on_hover_text(hover);
            }
            SheetsStatus::Failed(message) => {
                ui.add(
                    egui::Label::new(RichText::new("Failed").size(font_size).color(ERROR_TEXT))
                        .truncate(),
                )
                .on_hover_text(message);
            }
            SheetsStatus::Sending(_) => {
                ui.add(
                    egui::Label::new(RichText::new("Sending…").size(font_size).color(MUTED_TEXT))
                        .truncate(),
                );
            }
            SheetsStatus::Idle | SheetsStatus::Testing | SheetsStatus::Connected(_) => {}
        }
    }

    fn sheets_settings_panel(&mut self, ui: &mut egui::Ui) {
        Frame::new()
            .fill(PANEL)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(RichText::new("Google Sheets Setup").color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.show_sheets_settings = false;
                        }
                    });
                });

                ui.add_space(6.0);
                ui.label(RichText::new("Web App URL").small().color(MUTED_TEXT));
                let url_response = ui.add(
                    egui::TextEdit::singleline(&mut self.sheets_url_draft)
                        .hint_text("https://script.google.com/macros/s/.../exec")
                        .desired_width(f32::INFINITY),
                );
                if url_response.changed() {
                    self.sheets_feedback = None;
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Secret Token (optional)")
                        .small()
                        .color(MUTED_TEXT),
                );
                ui.horizontal(|ui| {
                    let toggle_width = 54.0;
                    let field_width = (ui.available_width() - toggle_width - 8.0).max(120.0);
                    let secret_response = ui.add_sized(
                        [field_width, 24.0],
                        egui::TextEdit::singleline(&mut self.sheets_secret_draft)
                            .password(!self.show_sheets_secret)
                            .hint_text("Matches SHARED_SECRET in Code.gs"),
                    );
                    if secret_response.changed() {
                        self.sheets_feedback = None;
                    }
                    let toggle_label = if self.show_sheets_secret {
                        "Hide"
                    } else {
                        "Show"
                    };
                    if ui
                        .add_sized([toggle_width, 24.0], Button::new(toggle_label))
                        .clicked()
                    {
                        self.show_sheets_secret = !self.show_sheets_secret;
                    }
                });

                ui.add_space(8.0);
                let has_unsaved_changes = self.sheets_url_draft.trim()
                    != self.sheets_config.webhook_url
                    || self.sheets_secret_draft.trim() != self.sheets_config.secret;

                ui.horizontal_wrapped(|ui| {
                    if ui.button("Save").clicked() {
                        self.save_sheets_settings();
                    }
                    if ui
                        .add_enabled(self.sheets_rx.is_none(), Button::new("Test"))
                        .on_hover_text("Verify the Web App URL and target sheet tab")
                        .clicked()
                    {
                        self.test_sheets_connection(ui.ctx());
                    }
                    if ui
                        .button("Copy Apps Script")
                        .on_hover_text("Copy Code.gs to clipboard for Extensions -> Apps Script")
                        .clicked()
                    {
                        ui.ctx().copy_text(APPS_SCRIPT_SOURCE.to_owned());
                        self.sheets_feedback =
                            Some("Copied Apps Script to clipboard.".to_owned());
                    }
                    if has_unsaved_changes {
                        ui.label(RichText::new("Unsaved changes").small().color(MUTED_TEXT));
                    }
                });

                if let Some(feedback) = &self.sheets_feedback {
                    ui.add_space(4.0);
                    ui.label(RichText::new(feedback).small().color(SUCCESS_TEXT));
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "1. Open your Google Sheet -> Extensions -> Apps Script.\n\
                         2. Click Copy Apps Script, paste (Ctrl+A, Ctrl+V) into Code.gs, set TARGET_SHEET_NAME (or leave blank for first tab), and save (Ctrl+S).\n\
                         3. Deploy -> New deployment (or Manage deployments -> Edit -> Version: New version) -> Web app (Execute as: Me, Who has access: Anyone).\n\
                         4. Paste the /exec URL above, click Save, then Test.",
                    )
                    .small()
                    .color(MUTED_TEXT),
                );
            });
    }

    fn install_update(&mut self, ctx: &egui::Context) {
        if self.install_rx.is_some() {
            return;
        }
        let Some(release) = self.release.clone() else {
            return;
        };
        let Some(installer_url) = release.installer_url() else {
            self.update_state = UpdateState::Failed(
                "The latest release does not contain a Windows installer.".to_owned(),
            );
            return;
        };

        self.update_state = UpdateState::Installing;
        let (tx, rx) = mpsc::channel();
        self.install_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(updater::download_and_launch_installer(&installer_url));
            repaint_ctx.request_repaint();
        });
        ctx.request_repaint();
    }

    fn controls(&mut self, ui: &mut egui::Ui, pinned_layout: Option<&PinnedLayout>) {
        let start_icon = if self.stopwatch.is_running() {
            Icon::Pause
        } else {
            Icon::Play
        };
        let start_tooltip = if self.stopwatch.is_running() {
            "Pause"
        } else if self.stopwatch.elapsed().is_zero() {
            "Start"
        } else {
            "Resume"
        };

        if let Some(layout) = pinned_layout {
            ui.allocate_ui_with_layout(
                Vec2::new(layout.inner_w, layout.controls_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = layout.controls_spacing;
                    ui.spacing_mut().button_padding = Vec2::new(4.0, 1.0);
                    let controls_radius = CornerRadius::same(layout.controls_radius);
                    if icon_button(
                        ui,
                        Vec2::new(layout.start_w, layout.controls_h),
                        start_icon,
                        layout.controls_icon_size,
                        ACCENT,
                        Stroke::NONE,
                        controls_radius,
                    )
                    .on_hover_text(start_tooltip)
                    .clicked()
                    {
                        self.stopwatch.toggle();
                    }

                    if ui
                        .add_enabled_ui(!self.stopwatch.elapsed().is_zero(), |ui| {
                            icon_button(
                                ui,
                                Vec2::new(layout.reset_w, layout.controls_h),
                                Icon::Reset,
                                layout.controls_icon_size,
                                PANEL_LIGHT,
                                Stroke::new(1.0_f32, BORDER_STROKE_COLOR),
                                controls_radius,
                            )
                            .on_hover_text("Reset")
                        })
                        .inner
                        .clicked()
                    {
                        self.stopwatch.reset();
                    }

                    let (label, enabled, tooltip) = self.sheets_send_button_spec(true);
                    if ui
                        .add_enabled_ui(enabled, |ui| {
                            ui.add_sized(
                                [layout.sheet_w, layout.controls_h],
                                Button::new(RichText::new(label).strong().size(layout.sheet_font_size))
                                    .fill(PANEL_LIGHT)
                                    .stroke(Stroke::new(1.0_f32, BORDER_STROKE_COLOR))
                                    .corner_radius(controls_radius),
                            )
                            .on_hover_text(tooltip)
                        })
                        .inner
                        .clicked()
                    {
                        self.send_current_time_to_sheets(ui.ctx());
                    }
                },
            );
            return;
        }

        ui.allocate_ui_with_layout(
            Vec2::new(400.0, 54.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if icon_button(
                    ui,
                    Vec2::new(132.0, 54.0),
                    start_icon,
                    20.0,
                    ACCENT,
                    Stroke::NONE,
                    CornerRadius::same(14),
                )
                .on_hover_text(start_tooltip)
                .clicked()
                {
                    self.stopwatch.toggle();
                }

                if ui
                    .add_enabled_ui(!self.stopwatch.elapsed().is_zero(), |ui| {
                        icon_button(
                            ui,
                            Vec2::new(88.0, 54.0),
                            Icon::Reset,
                            20.0,
                            PANEL_LIGHT,
                            Stroke::new(1.0_f32, BORDER_STROKE_COLOR),
                            CornerRadius::same(14),
                        )
                        .on_hover_text("Reset")
                    })
                    .inner
                    .clicked()
                {
                    self.stopwatch.reset();
                }

                let (label, enabled, tooltip) = self.sheets_send_button_spec(false);
                if ui
                    .add_enabled_ui(enabled, |ui| {
                        ui.add_sized(
                            [156.0, 54.0],
                            Button::new(RichText::new(label).strong().size(15.0))
                                .fill(PANEL_LIGHT)
                                .stroke(Stroke::new(1.0_f32, BORDER_STROKE_COLOR))
                                .corner_radius(CornerRadius::same(14)),
                        )
                        .on_hover_text(tooltip)
                    })
                    .inner
                    .clicked()
                {
                    self.send_current_time_to_sheets(ui.ctx());
                }
            },
        );
    }

    fn update_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        match &self.update_state {
            UpdateState::Checking => {
                ui.label(RichText::new("Checking for updates…").small());
            }
            UpdateState::Available => {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(TEXT, "A Stopwatch update is available.");
                    if ui.button("Install update").clicked() {
                        self.install_update(ui.ctx());
                    }
                });
            }
            UpdateState::Installing => {
                ui.label(RichText::new("Downloading update…").small());
            }
            UpdateState::Failed(message) => {
                ui.colored_label(TEXT, message);
                if ui.button("Retry update check").clicked() {
                    self.check_for_updates(ui.ctx());
                }
            }
            UpdateState::Current => {
                ui.label(RichText::new("Stopwatch is up to date.").small());
            }
            UpdateState::Idle | UpdateState::Unavailable => {}
        }
    }
}

fn format_sent_receipt(receipt: &SendReceipt) -> String {
    let mins = receipt
        .minutes
        .map_or_else(|| "time".to_owned(), |m| format!("{m} min"));
    let verb = if receipt.updated == Some(true) {
        "Updated"
    } else {
        "Logged"
    };
    let date_part = receipt
        .date
        .as_deref()
        .map_or_else(String::new, |date| format!(" for {date}"));
    let row_suffix = receipt
        .row
        .map_or_else(String::new, |row| format!(" (row {row})"));
    format!(
        "{verb} {mins}{date_part} on '{}'{row_suffix}",
        receipt.sheet
    )
}

#[derive(Clone, Copy)]
enum Icon {
    Play,
    Pause,
    Reset,
    Minimize,
    Expand,
    Pin,
    Close,
}

fn paint_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, size: f32, color: Color32) {
    let c = rect.center();
    let r = size * 0.5;
    match icon {
        Icon::Play => {
            let points = vec![
                egui::pos2(c.x - r * 0.55, c.y - r * 0.85),
                egui::pos2(c.x - r * 0.55, c.y + r * 0.85),
                egui::pos2(c.x + r * 0.90, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Pause => {
            let bar_w = (size * 0.28).max(2.0);
            let bar_h = size * 0.88;
            let gap = (size * 0.24).max(2.0);
            let offset = (bar_w + gap) * 0.5;
            let bar_size = Vec2::new(bar_w, bar_h);
            painter.rect_filled(
                egui::Rect::from_center_size(egui::pos2(c.x - offset, c.y), bar_size),
                CornerRadius::same(1),
                color,
            );
            painter.rect_filled(
                egui::Rect::from_center_size(egui::pos2(c.x + offset, c.y), bar_size),
                CornerRadius::same(1),
                color,
            );
        }
        Icon::Reset => {
            let radius = r * 0.78;
            let stroke_w = (size * 0.13).clamp(1.6, 2.6);
            let start_angle = 0.18 * std::f32::consts::PI;
            let end_angle = 1.76 * std::f32::consts::PI;
            let segments = 18;
            let points: Vec<egui::Pos2> = (0..=segments)
                .map(|i| {
                    let t = i as f32 / segments as f32;
                    let angle = start_angle + t * (end_angle - start_angle);
                    egui::pos2(c.x + angle.cos() * radius, c.y + angle.sin() * radius)
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(stroke_w, color)));

            let radial = egui::vec2(end_angle.cos(), end_angle.sin());
            let tangent = egui::vec2(-end_angle.sin(), end_angle.cos());
            let head = (size * 0.28).max(3.2);
            let end_pt = c + radial * radius;
            let tip = end_pt + tangent * (head * 0.7);
            let base = end_pt - tangent * (head * 0.3);
            let arrow = vec![
                tip,
                base + radial * (head * 0.7),
                base - radial * (head * 0.7),
            ];
            painter.add(egui::Shape::convex_polygon(arrow, color, Stroke::NONE));
        }
        Icon::Minimize => {
            let half = r * 0.72;
            let y = c.y + r * 0.28;
            let stroke = Stroke::new((size * 0.15).clamp(1.5, 2.2), color);
            painter.line_segment(
                [egui::pos2(c.x - half, y), egui::pos2(c.x + half, y)],
                stroke,
            );
        }
        Icon::Expand => {
            let half = r * 0.80;
            let arm = r * 0.56;
            let stroke = Stroke::new((size * 0.14).clamp(1.5, 2.2), color);
            let tr = egui::pos2(c.x + half, c.y - half);
            painter.line_segment([egui::pos2(c.x + r * 0.12, c.y - r * 0.12), tr], stroke);
            painter.line_segment([tr, egui::pos2(tr.x - arm, tr.y)], stroke);
            painter.line_segment([tr, egui::pos2(tr.x, tr.y + arm)], stroke);

            let bl = egui::pos2(c.x - half, c.y + half);
            painter.line_segment([egui::pos2(c.x - r * 0.12, c.y + r * 0.12), bl], stroke);
            painter.line_segment([bl, egui::pos2(bl.x + arm, bl.y)], stroke);
            painter.line_segment([bl, egui::pos2(bl.x, bl.y - arm)], stroke);
        }
        Icon::Pin => {
            let outer = egui::Rect::from_center_size(c, Vec2::new(size * 1.05, size * 0.85));
            let stroke = Stroke::new((size * 0.11).clamp(1.5, 2.2), color);
            painter.rect_stroke(
                outer,
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            let inset = stroke.width + 1.5;
            let inner_w = (outer.width() - inset * 2.0) * 0.46;
            let inner_h = (outer.height() - inset * 2.0) * 0.46;
            let badge = egui::Rect::from_min_size(
                egui::pos2(outer.max.x - inset - inner_w, outer.min.y + inset),
                Vec2::new(inner_w, inner_h),
            );
            painter.rect_filled(badge, CornerRadius::same(1), color);
        }
        Icon::Close => {
            let half = r * 0.72;
            let stroke = Stroke::new((size * 0.15).clamp(1.5, 2.2), color);
            painter.line_segment(
                [
                    egui::pos2(c.x - half, c.y - half),
                    egui::pos2(c.x + half, c.y + half),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + half, c.y - half),
                    egui::pos2(c.x - half, c.y + half),
                ],
                stroke,
            );
        }
    }
}

fn icon_button(
    ui: &mut egui::Ui,
    size: Vec2,
    icon: Icon,
    icon_size: f32,
    fill: Color32,
    stroke: Stroke,
    corner_radius: CornerRadius,
) -> egui::Response {
    let response = ui.add_sized(
        size,
        Button::new("")
            .min_size(size)
            .fill(fill)
            .stroke(stroke)
            .corner_radius(corner_radius)
            .sense(egui::Sense::click()),
    );
    let icon_color = ui.style().interact(&response).fg_stroke.color;
    paint_icon(ui.painter(), response.rect, icon, icon_size, icon_color);
    response
}

fn pinned_resize_handles(
    screen_rect: egui::Rect,
    layout: &PinnedLayout,
) -> [(ResizeDirection, CursorIcon, egui::Rect); 4] {
    let c = PINNED_RESIZE_CORNER_HIT;
    // Keep the top-right handle inside the outer margin so it never overlaps Close.
    let ne = layout.margin.clamp(8.0, PINNED_RESIZE_CORNER_HIT);
    [
        (
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
            egui::Rect::from_min_max(
                egui::pos2(screen_rect.max.x - c, screen_rect.max.y - c),
                screen_rect.max,
            ),
        ),
        (
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
            egui::Rect::from_min_max(
                egui::pos2(screen_rect.min.x, screen_rect.max.y - c),
                egui::pos2(screen_rect.min.x + c, screen_rect.max.y),
            ),
        ),
        (
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
            egui::Rect::from_min_max(
                screen_rect.min,
                egui::pos2(screen_rect.min.x + c, screen_rect.min.y + c),
            ),
        ),
        (
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
            egui::Rect::from_min_max(
                egui::pos2(screen_rect.max.x - ne, screen_rect.min.y),
                egui::pos2(screen_rect.max.x, screen_rect.min.y + ne),
            ),
        ),
    ]
}

impl StopwatchApp {
    fn handle_background_drag(
        &mut self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        rect: egui::Rect,
        pinned_layout: Option<&PinnedLayout>,
    ) {
        let bg_probe = ui.interact(
            rect,
            egui::Id::new("window_background_drag"),
            egui::Sense::click(),
        );
        let (primary_pressed, primary_down, pointer_moved, press_pos) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.pointer.button_down(egui::PointerButton::Primary),
                i.pointer.delta() != Vec2::ZERO,
                i.pointer.press_origin().or_else(|| i.pointer.interact_pos()),
            )
        });
        let in_resize_corner = pinned_layout.is_some_and(|layout| {
            press_pos.is_some_and(|pos| {
                pinned_resize_handles(rect, layout)
                    .iter()
                    .any(|(_, _, handle_rect)| handle_rect.contains(pos))
            })
        });
        if !primary_down {
            self.background_drag_eligible = false;
            self.background_drag_started = false;
        } else {
            if primary_pressed
                && !in_resize_corner
                && bg_probe.is_pointer_button_down_on()
                && ctx.dragged_id().is_none()
            {
                self.background_drag_eligible = true;
            }
            if self.background_drag_eligible
                && !self.background_drag_started
                && ctx.dragged_id().is_none()
                && pointer_moved
            {
                self.background_drag_started = true;
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
        }
    }

    fn handle_pinned_resize_handles(
        &mut self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        screen_rect: egui::Rect,
        layout: &PinnedLayout,
    ) {
        let primary_pressed = ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
        for (idx, (dir, cursor, rect)) in pinned_resize_handles(screen_rect, layout)
            .into_iter()
            .enumerate()
        {
            let response = ui.interact(
                rect,
                egui::Id::new(("pinned_resize_handle", idx)),
                egui::Sense::click_and_drag(),
            );
            let active = response.hovered() || response.is_pointer_button_down_on();
            if active {
                ctx.set_cursor_icon(cursor);
            }
            if dir == ResizeDirection::SouthEast {
                let r = f32::from(layout.corner_radius);
                let grip_color = if active { ACCENT } else { CHROME_STROKE_COLOR };
                let stroke = Stroke::new(1.2_f32, grip_color);
                ui.painter().line_segment(
                    [
                        egui::pos2(screen_rect.max.x - r * 0.68, screen_rect.max.y - r * 0.26),
                        egui::pos2(screen_rect.max.x - r * 0.26, screen_rect.max.y - r * 0.68),
                    ],
                    stroke,
                );
                ui.painter().line_segment(
                    [
                        egui::pos2(screen_rect.max.x - r * 0.46, screen_rect.max.y - r * 0.26),
                        egui::pos2(screen_rect.max.x - r * 0.26, screen_rect.max.y - r * 0.46),
                    ],
                    stroke,
                );
            }
            if response.is_pointer_button_down_on() && primary_pressed {
                self.pending_pin_position_frames = 0;
                self.background_drag_eligible = false;
                self.background_drag_started = false;
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    }

    fn show_ui(&mut self, ctx: &egui::Context) -> egui::Rect {
        let mut used_rect = egui::Rect::NOTHING;
        if self.pinned {
            self.sync_pinned_size(ctx);
            let screen_rect = ctx.screen_rect();
            let layout = PinnedLayout::from_size(screen_rect.size());
            let inner_rect = screen_rect.shrink(layout.margin);
            egui::CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| {
                    ui.painter().rect(
                        screen_rect,
                        CornerRadius::same(layout.corner_radius),
                        BACKGROUND,
                        Stroke::new(1.0_f32, BORDER_STROKE_COLOR),
                        egui::StrokeKind::Inside,
                    );
                    self.handle_background_drag(ctx, ui, screen_rect, Some(&layout));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
                        used_rect = self.show_pinned_contents(ctx, ui, &layout);
                    });
                    self.handle_pinned_resize_handles(ctx, ui, screen_rect, &layout);
                });
        } else {
            let screen_rect = ctx.screen_rect();
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(BACKGROUND)
                        .inner_margin(Margin::symmetric(24, 8)),
                )
                .show(ctx, |ui| {
                    self.handle_background_drag(ctx, ui, screen_rect, None);
                    used_rect = self.show_panel_contents(ctx, ui);
                });
        }
        used_rect
    }

    fn show_pinned_contents(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        layout: &PinnedLayout,
    ) -> egui::Rect {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.allocate_ui_with_layout(
            Vec2::new(layout.inner_w, layout.chrome_btn_h),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = layout.chrome_spacing;
                ui.spacing_mut().button_padding = Vec2::ZERO;
                let chrome_size = Vec2::new(layout.chrome_btn_w, layout.chrome_btn_h);
                let chrome_stroke = Stroke::new(1.0_f32, CHROME_STROKE_COLOR);
                let chrome_radius = CornerRadius::same(layout.chrome_radius);

                if icon_button(
                    ui,
                    chrome_size,
                    Icon::Close,
                    layout.chrome_icon_size,
                    PANEL,
                    chrome_stroke,
                    chrome_radius,
                )
                .on_hover_text("Close")
                .clicked()
                {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if icon_button(
                    ui,
                    chrome_size,
                    Icon::Expand,
                    layout.chrome_icon_size,
                    PANEL,
                    chrome_stroke,
                    chrome_radius,
                )
                .on_hover_text("Unpin window")
                .clicked()
                {
                    self.toggle_pinned(ctx);
                }
                if icon_button(
                    ui,
                    chrome_size,
                    Icon::Minimize,
                    layout.chrome_icon_size,
                    PANEL,
                    chrome_stroke,
                    chrome_radius,
                )
                .on_hover_text("Minimize")
                .clicked()
                {
                    self.pending_pin_position_frames = 0;
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                let status_width = ui.available_width().max(0.0);
                if status_width > 0.0 {
                    ui.allocate_ui_with_layout(
                        Vec2::new(status_width, layout.chrome_btn_h),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            self.pinned_sheets_status(ui, layout.status_font_size);
                        },
                    );
                }
            },
        );

        ui.allocate_ui_with_layout(
            Vec2::new(layout.inner_w, layout.middle_h),
            Layout::centered_and_justified(Direction::TopDown),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(self.stopwatch.formatted())
                            .monospace()
                            .color(TEXT)
                            .size(layout.timer_font_size),
                    )
                    .extend(),
                );
            },
        );

        self.controls(ui, Some(layout));

        ui.min_rect()
    }

    fn show_panel_contents(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> egui::Rect {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(APP_NAME).color(TEXT).size(26.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(
                    ui,
                    Vec2::new(42.0, 36.0),
                    Icon::Pin,
                    18.0,
                    PANEL_LIGHT,
                    Stroke::new(1.0_f32, BORDER_STROKE_COLOR),
                    CornerRadius::same(14),
                )
                .on_hover_text("Pin to top right")
                .clicked()
                {
                    self.toggle_pinned(ctx);
                }
                let mut sheets_button = Button::new(RichText::new("Sheets").strong().size(14.0))
                    .fill(PANEL_LIGHT)
                    .stroke(if self.show_sheets_settings {
                        Stroke::new(1.5_f32, ACCENT)
                    } else {
                        Stroke::new(1.0_f32, Color32::from_rgb(73, 98, 130))
                    })
                    .corner_radius(CornerRadius::same(14))
                    .min_size(Vec2::new(72.0, 36.0));
                if self.sheets_config.is_configured() && !self.show_sheets_settings {
                    sheets_button = sheets_button.stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgb(95, 136, 175),
                    ));
                }
                if ui
                    .add(sheets_button)
                    .on_hover_text("Configure Google Sheets integration")
                    .clicked()
                {
                    self.show_sheets_settings = !self.show_sheets_settings;
                }
            });
        });

        ui.add_space(22.0);

        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.label(
                RichText::new(self.stopwatch.formatted())
                    .monospace()
                    .color(TEXT)
                    .size(64.0),
            );
            ui.add_space(20.0);
            self.controls(ui, None);
            self.sheets_status_row(ui);
        });

        ui.add_space(10.0);
        egui::ScrollArea::vertical()
            .id_salt("main_lower_scroll")
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.show_sheets_settings {
                    self.sheets_settings_panel(ui);
                    ui.add_space(12.0);
                }

                self.update_panel(ui);
            });

        ui.min_rect()
    }
}

impl eframe::App for StopwatchApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.pinned {
            egui::Rgba::TRANSPARENT.to_array()
        } else {
            egui::Rgba::from(BACKGROUND).to_array()
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.position_pinned_window(ctx, frame);
        self.handle_background_work(ctx);
        if self.stopwatch.is_running() {
            ctx.request_repaint_after(if self.pinned {
                PINNED_TIMER_REFRESH_INTERVAL
            } else {
                TIMER_REFRESH_INTERVAL
            });
        }
        if self.update_rx.is_some() || self.install_rx.is_some() || self.sheets_rx.is_some() {
            ctx.request_repaint_after(BACKGROUND_POLL_INTERVAL);
        }

        let _ = self.show_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_state();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App as _;

    fn run_layout(app: &mut StopwatchApp, size: [f32; 2]) -> (egui::Rect, egui::FullOutput) {
        let ctx = egui::Context::default();
        StopwatchApp::apply_theme(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::from(size),
            )),
            ..Default::default()
        };
        let mut used_rect = egui::Rect::NOTHING;
        let mut full_output = egui::FullOutput::default();
        for _ in 0..2 {
            full_output = ctx.run(raw_input.clone(), |ctx| {
                used_rect = app.show_ui(ctx);
            });
        }
        (used_rect, full_output)
    }

    fn run_pinned_layout_at(
        app: &mut StopwatchApp,
        size: [f32; 2],
    ) -> (egui::Rect, egui::FullOutput) {
        app.pinned = true;
        run_layout(app, size)
    }

    fn run_pinned_layout(app: &mut StopwatchApp) -> (egui::Rect, egui::FullOutput) {
        run_pinned_layout_at(app, PINNED_DEFAULT_SIZE)
    }

    fn find_pinned_panel_rect_in_shape(
        shape: &egui::Shape,
        corner_radius: u8,
    ) -> Option<&egui::epaint::RectShape> {
        match shape {
            egui::Shape::Rect(rect_shape)
                if rect_shape.fill == BACKGROUND
                    && rect_shape.corner_radius == CornerRadius::same(corner_radius) =>
            {
                Some(rect_shape)
            }
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|s| find_pinned_panel_rect_in_shape(s, corner_radius)),
            _ => None,
        }
    }

    fn find_pinned_panel_rect(
        shapes: &[egui::epaint::ClippedShape],
        corner_radius: u8,
    ) -> Option<&egui::epaint::RectShape> {
        shapes
            .iter()
            .find_map(|clipped| find_pinned_panel_rect_in_shape(&clipped.shape, corner_radius))
    }

    fn find_rects_in_shape(
        shape: &egui::Shape,
        predicate: &impl Fn(&egui::epaint::RectShape) -> bool,
        out: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::Shape::Rect(rect_shape) if predicate(rect_shape) => out.push(rect_shape.rect),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    find_rects_in_shape(s, predicate, out);
                }
            }
            _ => {}
        }
    }

    fn find_rects(
        shapes: &[egui::epaint::ClippedShape],
        predicate: impl Fn(&egui::epaint::RectShape) -> bool,
    ) -> Vec<egui::Rect> {
        let mut out = Vec::new();
        for clipped in shapes {
            find_rects_in_shape(&clipped.shape, &predicate, &mut out);
        }
        out
    }

    fn find_rect_in_shape(
        shape: &egui::Shape,
        predicate: &impl Fn(&egui::epaint::RectShape) -> bool,
    ) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Rect(rect_shape) if predicate(rect_shape) => Some(rect_shape.rect),
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|s| find_rect_in_shape(s, predicate)),
            _ => None,
        }
    }

    fn find_rect(
        shapes: &[egui::epaint::ClippedShape],
        predicate: impl Fn(&egui::epaint::RectShape) -> bool,
    ) -> Option<egui::Rect> {
        shapes
            .iter()
            .find_map(|clipped| find_rect_in_shape(&clipped.shape, &predicate))
    }

    fn simulate_drag(
        app: &mut StopwatchApp,
        size: [f32; 2],
        start: egui::Pos2,
        delta: Vec2,
    ) -> (Vec<ViewportCommand>, Vec<egui::epaint::ClippedShape>, CursorIcon) {
        let ctx = egui::Context::default();
        StopwatchApp::apply_theme(&ctx);
        let screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::from(size),
        ));
        let mut run_frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect,
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                let _ = app.show_ui(ctx);
            })
        };

        let _ = run_frame(vec![]);
        let hover_output = run_frame(vec![egui::Event::PointerMoved(start)]);
        let hover_cursor = hover_output.platform_output.cursor_icon;
        let press_output = run_frame(vec![egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let move_output = run_frame(vec![egui::Event::PointerMoved(start + delta)]);

        let mut commands = Vec::new();
        for output in [press_output, move_output] {
            if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
                commands.extend(viewport.commands.iter().cloned());
            }
        }
        (commands, hover_output.shapes, hover_cursor)
    }

    fn simulate_click(
        app: &mut StopwatchApp,
        size: [f32; 2],
        pos: egui::Pos2,
    ) -> Vec<ViewportCommand> {
        let ctx = egui::Context::default();
        StopwatchApp::apply_theme(&ctx);
        let screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::from(size),
        ));
        let mut run_frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect,
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                let _ = app.show_ui(ctx);
            })
        };

        let _ = run_frame(vec![]);
        let _ = run_frame(vec![egui::Event::PointerMoved(pos)]);
        let press_output = run_frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let release_output = run_frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);

        let mut commands = Vec::new();
        for output in [press_output, release_output] {
            if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
                commands.extend(viewport.commands.iter().cloned());
            }
        }
        commands
    }

    fn has_start_drag(commands: &[ViewportCommand]) -> bool {
        commands
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::StartDrag))
    }

    #[test]
    fn sheets_send_button_spec_matches_compact_and_full_states() {
        let mut app = StopwatchApp::default();
        assert_eq!(
            app.sheets_send_button_spec(true),
            ("Setup", true, "Configure your Google Apps Script Web App URL")
        );
        assert_eq!(
            app.sheets_send_button_spec(false),
            (
                "Setup Sheets",
                true,
                "Configure your Google Apps Script Web App URL"
            )
        );

        app.sheets_config.webhook_url = "https://script.google.com/macros/s/test/exec".to_owned();
        assert_eq!(
            app.sheets_send_button_spec(true),
            (
                "Sheet",
                false,
                "Send to Sheets (start the stopwatch first)"
            )
        );
        assert_eq!(
            app.sheets_send_button_spec(false),
            ("Send to Sheets", false, "Start the stopwatch first")
        );

        app.stopwatch.toggle();
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(
            app.sheets_send_button_spec(true),
            (
                "Sheet",
                true,
                "Log today's date and elapsed time (in minutes) to Google Sheets"
            )
        );
        assert_eq!(
            app.sheets_send_button_spec(false),
            (
                "Send to Sheets",
                true,
                "Log today's date and elapsed time (in minutes) to Google Sheets"
            )
        );

        let (_tx, rx) = mpsc::channel();
        app.sheets_rx = Some(rx);
        assert_eq!(
            app.sheets_send_button_spec(true),
            ("…", false, "Sending stopwatch entry to Google Sheets")
        );
        assert_eq!(
            app.sheets_send_button_spec(false),
            ("Sending…", false, "Sending stopwatch entry to Google Sheets")
        );
    }

    #[test]
    fn pinned_layout_fits_within_pinned_size_across_states() {
        let test_sizes = [
            PINNED_DEFAULT_SIZE,
            PINNED_MIN_SIZE,
            [256.0, 150.0],
            [380.0, 110.0],
            [190.0, 220.0],
            PINNED_MAX_SIZE,
        ];

        for size in test_sizes {
            let layout = PinnedLayout::from_size(Vec2::from(size));

            let mut unconfigured = StopwatchApp::default();
            let mut configured_running = StopwatchApp::default();
            configured_running.sheets_config.webhook_url =
                "https://script.google.com/macros/s/test/exec".to_owned();
            configured_running.stopwatch.toggle();
            std::thread::sleep(Duration::from_millis(2));

            let mut sending = StopwatchApp::default();
            sending.sheets_config.webhook_url =
                "https://script.google.com/macros/s/test/exec".to_owned();
            let (_tx, rx) = mpsc::channel();
            sending.sheets_rx = Some(rx);
            sending.sheets_status = SheetsStatus::Sending(12);

            let mut sent = StopwatchApp::default();
            sent.sheets_config.webhook_url =
                "https://script.google.com/macros/s/test/exec".to_owned();
            sent.sheets_status = SheetsStatus::Sent(SendReceipt {
                spreadsheet: Some("Time Log".to_owned()),
                sheet: "Sheet1".to_owned(),
                date: Some("2026-11-22".to_owned()),
                minutes: Some(125),
                row: Some(4),
                updated: Some(false),
            });

            let mut failed = StopwatchApp::default();
            failed.sheets_config.webhook_url =
                "https://script.google.com/macros/s/test/exec".to_owned();
            failed.sheets_status = SheetsStatus::Failed("Network timeout".to_owned());

            for (name, app) in [
                ("unconfigured", &mut unconfigured),
                ("configured_running", &mut configured_running),
                ("sending", &mut sending),
                ("sent", &mut sent),
                ("failed", &mut failed),
            ] {
                let (used_rect, full_output) = run_pinned_layout_at(app, size);
                assert_eq!(
                    app.clear_color(&egui::Visuals::dark())[3],
                    0.0,
                    "{name}@{size:?}: pinned mode must use transparent clear_color"
                );
                let panel_rect = find_pinned_panel_rect(&full_output.shapes, layout.corner_radius)
                    .expect("pinned panel rect shape with rounded corners must be emitted");
                assert!(
                    panel_rect.stroke.width >= 1.0,
                    "{name}@{size:?}: pinned panel border stroke must be visible: {:?}",
                    panel_rect.stroke
                );
                let stroke_outset = match panel_rect.stroke_kind {
                    egui::StrokeKind::Inside => 0.0,
                    egui::StrokeKind::Middle => panel_rect.stroke.width * 0.5,
                    egui::StrokeKind::Outside => panel_rect.stroke.width,
                };
                assert!(
                    panel_rect.rect.min.x - stroke_outset >= -0.01
                        && panel_rect.rect.min.y - stroke_outset >= -0.01
                        && panel_rect.rect.max.x + stroke_outset <= size[0] + 0.01
                        && panel_rect.rect.max.y + stroke_outset <= size[1] + 0.01,
                    "{name}@{size:?}: pinned border clipped outside window bounds: rect={:?}, stroke_kind={:?}, stroke_width={}",
                    panel_rect.rect,
                    panel_rect.stroke_kind,
                    panel_rect.stroke.width
                );
                assert!(
                    (panel_rect.rect.width() - size[0]).abs() <= 0.5
                        && (panel_rect.rect.height() - size[1]).abs() <= 0.5,
                    "{name}@{size:?}: pinned panel rect did not fill size: rect={:?}",
                    panel_rect.rect
                );
                let used_height = used_rect.max.y + layout.margin;
                assert!(
                    used_rect.max.x + layout.margin <= size[0] + 0.5,
                    "{name}@{size:?}: width overflowed pinned bounds: used_rect={used_rect:?}"
                );
                assert!(
                    used_height <= size[1] + 0.5,
                    "{name}@{size:?}: height overflowed pinned bounds: used_rect={used_rect:?}"
                );
                assert!(
                    used_height >= size[1] - 6.0,
                    "{name}@{size:?}: excessive vertical slack (used_height={used_height}, target={}): used_rect={used_rect:?}",
                    size[1]
                );
            }
        }
    }

    #[test]
    fn unpinned_layout_fits_within_unpinned_size() {
        let mut unconfigured = StopwatchApp::default();

        let mut running = StopwatchApp::default();
        running.sheets_config.webhook_url =
            "https://script.google.com/macros/s/test/exec".to_owned();
        running.stopwatch.toggle();
        std::thread::sleep(Duration::from_millis(2));

        let mut sent = StopwatchApp::default();
        sent.sheets_config.webhook_url =
            "https://script.google.com/macros/s/test/exec".to_owned();
        sent.sheets_status = SheetsStatus::Sent(SendReceipt {
            spreadsheet: Some("Time Log".to_owned()),
            sheet: "Sheet1".to_owned(),
            date: Some("2026-11-22".to_owned()),
            minutes: Some(45),
            row: Some(2),
            updated: Some(true),
        });

        for (name, app) in [
            ("unconfigured", &mut unconfigured),
            ("running", &mut running),
            ("sent", &mut sent),
        ] {
            app.pinned = false;
            assert_eq!(
                app.clear_color(&egui::Visuals::dark())[3],
                1.0,
                "{name}: unpinned mode must use opaque clear_color"
            );
            let (used_rect, _) = run_layout(app, UNPINNED_SIZE);
            assert!(
                used_rect.max.x + 24.0 <= UNPINNED_SIZE[0] + 0.5,
                "{name}: width overflowed unpinned bounds: used_rect={used_rect:?}"
            );
        }
    }

    #[test]
    fn background_whitespace_drag_moves_window_without_stealing_widget_interactions() {
        let mut pinned_top_left = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (cmds, _, _) = simulate_drag(
            &mut pinned_top_left,
            PINNED_DEFAULT_SIZE,
            egui::pos2(24.0, 20.0),
            Vec2::new(12.0, 8.0),
        );
        assert!(
            has_start_drag(&cmds),
            "pinned top-left whitespace drag (former Move spot) should emit StartDrag: {cmds:?}"
        );

        let mut pinned_top = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (cmds, _, _) = simulate_drag(
            &mut pinned_top,
            PINNED_DEFAULT_SIZE,
            egui::pos2(80.0, 20.0),
            Vec2::new(12.0, 8.0),
        );
        assert!(
            has_start_drag(&cmds),
            "pinned top-bar whitespace drag should emit StartDrag: {cmds:?}"
        );

        let mut pinned_timer = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (cmds, _, _) = simulate_drag(
            &mut pinned_timer,
            PINNED_DEFAULT_SIZE,
            egui::pos2(104.0, 55.0),
            Vec2::new(10.0, 6.0),
        );
        assert!(
            has_start_drag(&cmds),
            "pinned timer label drag should emit StartDrag: {cmds:?}"
        );

        let mut pinned_btn = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (_, output) = run_pinned_layout(&mut pinned_btn);
        let accent_rect = find_rect(&output.shapes, |r| r.fill == ACCENT)
            .expect("pinned start button rect must exist");
        let (cmds, _, _) = simulate_drag(
            &mut pinned_btn,
            PINNED_DEFAULT_SIZE,
            accent_rect.center(),
            Vec2::new(8.0, 4.0),
        );
        assert!(
            !has_start_drag(&cmds),
            "dragging on pinned Start/Pause button must not emit StartDrag: {cmds:?}"
        );

        let mut unpinned_upper = StopwatchApp::default();
        let (cmds, _, _) = simulate_drag(
            &mut unpinned_upper,
            UNPINNED_SIZE,
            egui::pos2(40.0, 110.0),
            Vec2::new(14.0, 10.0),
        );
        assert!(
            has_start_drag(&cmds),
            "unpinned upper whitespace drag should emit StartDrag: {cmds:?}"
        );

        let mut unpinned_lower = StopwatchApp::default();
        let (cmds, _, _) = simulate_drag(
            &mut unpinned_lower,
            UNPINNED_SIZE,
            egui::pos2(280.0, 380.0),
            Vec2::new(14.0, 10.0),
        );
        assert!(
            has_start_drag(&cmds),
            "unpinned lower ScrollArea whitespace drag should emit StartDrag: {cmds:?}"
        );

        let mut unpinned_btn = StopwatchApp::default();
        let (_, output) = run_layout(&mut unpinned_btn, UNPINNED_SIZE);
        let accent_rect = find_rect(&output.shapes, |r| r.fill == ACCENT)
            .expect("unpinned start button rect must exist");
        let (cmds, _, _) = simulate_drag(
            &mut unpinned_btn,
            UNPINNED_SIZE,
            accent_rect.center(),
            Vec2::new(10.0, 6.0),
        );
        assert!(
            !has_start_drag(&cmds),
            "dragging on unpinned Start/Pause button must not emit StartDrag: {cmds:?}"
        );

        let mut unpinned_input = StopwatchApp {
            show_sheets_settings: true,
            ..Default::default()
        };
        let (_, output) = run_layout(&mut unpinned_input, UNPINNED_SIZE);
        let text_edit_rect = find_rect(&output.shapes, |r| {
            r.fill == PANEL_LIGHT
                && r.rect.width() > 200.0
                && r.rect.height() < 40.0
                && r.rect.min.y > 220.0
        })
        .expect("Web App URL TextEdit rect must exist");
        let (cmds, _, _) = simulate_drag(
            &mut unpinned_input,
            UNPINNED_SIZE,
            text_edit_rect.center(),
            Vec2::new(16.0, 0.0),
        );
        assert!(
            !has_start_drag(&cmds),
            "dragging inside TextEdit must not emit StartDrag: {cmds:?}"
        );

        let mut stationary_click = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (cmds, _, _) = simulate_drag(
            &mut stationary_click,
            PINNED_DEFAULT_SIZE,
            egui::pos2(80.0, 20.0),
            Vec2::ZERO,
        );
        assert!(
            !has_start_drag(&cmds),
            "stationary press on whitespace without movement must not emit StartDrag: {cmds:?}"
        );
    }

    #[test]
    fn app_icon_png_decodes_to_expected_rgba() {
        let icon = load_app_icon().expect("assets/icon.png should decode");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn app_icon_ico_has_multi_resolution_frames() {
        let bytes = include_bytes!("../assets/icon.ico");
        assert!(bytes.len() >= 6);
        assert_eq!(&bytes[0..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        assert!(bytes.len() >= 6 + count * 16);

        let mut sizes = Vec::with_capacity(count);
        for idx in 0..count {
            let entry = &bytes[6 + idx * 16..6 + (idx + 1) * 16];
            let width = if entry[0] == 0 {
                256
            } else {
                u16::from(entry[0])
            };
            let height = if entry[1] == 0 {
                256
            } else {
                u16::from(entry[1])
            };
            assert_eq!(width, height);
            let data_size =
                u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let data_offset =
                u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            assert!(data_offset + data_size <= bytes.len());
            sizes.push(width);
        }

        for expected in [16, 24, 32, 48, 64, 256] {
            assert!(
                sizes.contains(&expected),
                "missing {expected}x{expected} frame in assets/icon.ico: {sizes:?}"
            );
        }
    }

    #[test]
    fn build_viewport_configures_pinned_and_unpinned_windows() {
        let unpinned = build_viewport(false, PINNED_DEFAULT_SIZE);
        assert_eq!(unpinned.inner_size, Some(Vec2::from(UNPINNED_SIZE)));
        assert_eq!(unpinned.min_inner_size, Some(Vec2::new(400.0, 300.0)));
        assert_eq!(unpinned.max_inner_size, None);
        assert_eq!(unpinned.resizable, Some(true));
        assert_eq!(unpinned.decorations, None);
        assert_eq!(unpinned.window_level, None);
        assert_eq!(unpinned.transparent, Some(true));

        let pinned = build_viewport(true, PINNED_DEFAULT_SIZE);
        assert_eq!(pinned.inner_size, Some(Vec2::from(PINNED_DEFAULT_SIZE)));
        assert_eq!(pinned.min_inner_size, Some(Vec2::from(PINNED_MIN_SIZE)));
        assert_eq!(pinned.max_inner_size, Some(Vec2::from(PINNED_MAX_SIZE)));
        assert_eq!(pinned.resizable, Some(true));
        assert_eq!(pinned.decorations, Some(false));
        assert_eq!(pinned.window_level, Some(WindowLevel::AlwaysOnTop));
        assert_eq!(pinned.transparent, Some(true));

        let custom = build_viewport(true, [300.0, 180.0]);
        assert_eq!(custom.inner_size, Some(Vec2::new(300.0, 180.0)));

        let too_small = build_viewport(true, [100.0, 50.0]);
        assert_eq!(too_small.inner_size, Some(Vec2::from(PINNED_MIN_SIZE)));

        let too_large = build_viewport(true, [900.0, 700.0]);
        assert_eq!(too_large.inner_size, Some(Vec2::from(PINNED_MAX_SIZE)));
    }

    #[test]
    fn on_exit_saves_running_stopwatch_and_pinned_state_and_restores_paused() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let temp_dir = std::env::temp_dir().join(format!(
            "stopwatch-app-state-test-{}-{nanos}",
            std::process::id()
        ));
        let state_file = temp_dir.join("state.json");

        let mut app = StopwatchApp::from_state(AppState::default(), Some(state_file.clone()));
        app.stopwatch.toggle();
        std::thread::sleep(Duration::from_millis(25));
        app.pinned = true;
        app.pinned_size = [244.0, 142.0];

        app.on_exit(None);

        let loaded = state::load_state_from(&state_file).unwrap();
        assert!(loaded.pinned);
        assert!(loaded.elapsed_ms >= 15);
        assert_eq!(loaded.pinned_size, Some([244, 142]));

        let mut restored = StopwatchApp::from_state(loaded.clone(), Some(state_file.clone()));
        assert!(!restored.stopwatch.is_running());
        assert_eq!(restored.stopwatch.elapsed(), loaded.elapsed());
        assert!(restored.pinned);
        assert_eq!(restored.pinned_size, [244.0, 142.0]);
        assert_eq!(restored.pending_pin_position_frames, 3);

        restored.stopwatch.reset();
        restored.pinned = false;
        restored.on_exit(None);

        let cleared = state::load_state_from(&state_file).unwrap();
        assert_eq!(cleared.elapsed_ms, 0);
        assert!(!cleared.pinned);
        assert_eq!(cleared.pinned_size, Some([244, 142]));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn pinned_default_size_is_smaller_than_previous_size_and_within_bounds() {
        const {
            assert!(PINNED_DEFAULT_SIZE[0] < 256.0);
            assert!(PINNED_DEFAULT_SIZE[1] < 150.0);
            assert!(PINNED_MIN_SIZE[0] <= PINNED_DEFAULT_SIZE[0]);
            assert!(PINNED_MIN_SIZE[1] <= PINNED_DEFAULT_SIZE[1]);
            assert!(PINNED_DEFAULT_SIZE[0] <= PINNED_MAX_SIZE[0]);
            assert!(PINNED_DEFAULT_SIZE[1] <= PINNED_MAX_SIZE[1]);
        }
    }

    #[test]
    fn pinned_corner_drag_emits_begin_resize_and_sets_cursor_without_start_drag() {
        let size = PINNED_DEFAULT_SIZE;
        let corners = [
            (
                "SouthEast",
                egui::pos2(size[0] - 4.0, size[1] - 4.0),
                Vec2::new(10.0, 8.0),
                ResizeDirection::SouthEast,
                CursorIcon::ResizeNwSe,
            ),
            (
                "SouthWest",
                egui::pos2(4.0, size[1] - 4.0),
                Vec2::new(-10.0, 8.0),
                ResizeDirection::SouthWest,
                CursorIcon::ResizeNeSw,
            ),
            (
                "NorthWest",
                egui::pos2(4.0, 4.0),
                Vec2::new(-10.0, -8.0),
                ResizeDirection::NorthWest,
                CursorIcon::ResizeNwSe,
            ),
            (
                "NorthEast",
                egui::pos2(size[0] - 3.0, 3.0),
                Vec2::new(10.0, -8.0),
                ResizeDirection::NorthEast,
                CursorIcon::ResizeNeSw,
            ),
        ];

        for (name, pos, delta, expected_dir, expected_cursor) in corners {
            let mut app = StopwatchApp {
                pinned: true,
                ..Default::default()
            };
            let (cmds, _, cursor) = simulate_drag(&mut app, size, pos, delta);
            assert_eq!(
                cursor, expected_cursor,
                "{name}: expected cursor {expected_cursor:?}, got {cursor:?}"
            );
            assert!(
                cmds.iter()
                    .any(|cmd| matches!(cmd, ViewportCommand::BeginResize(dir) if *dir == expected_dir)),
                "{name}: expected BeginResize({expected_dir:?}) in {cmds:?}"
            );
            assert!(
                !has_start_drag(&cmds),
                "{name}: corner resize must not emit StartDrag: {cmds:?}"
            );
        }

        let mut close_app = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (_, output) = run_pinned_layout(&mut close_app);
        let mut chrome_rects = find_rects(&output.shapes, |r| {
            r.fill == PANEL && r.rect.width() <= 30.0 && r.rect.height() <= 30.0
        });
        chrome_rects.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
        let close_rect = chrome_rects
            .last()
            .copied()
            .expect("pinned close button rect must exist");
        let close_cmds = simulate_click(&mut close_app, size, close_rect.center());
        assert!(
            close_cmds
                .iter()
                .any(|cmd| matches!(cmd, ViewportCommand::Close)),
            "clicking Close button should emit Close: {close_cmds:?}"
        );
        assert!(
            !close_cmds
                .iter()
                .any(|cmd| matches!(cmd, ViewportCommand::BeginResize(_))),
            "clicking Close button must not emit BeginResize: {close_cmds:?}"
        );
    }

    #[test]
    fn pinned_minimize_button_emits_minimized_command() {
        let mut app = StopwatchApp {
            pinned: true,
            ..Default::default()
        };
        let (_, output) = run_pinned_layout(&mut app);
        let mut chrome_rects = find_rects(&output.shapes, |r| {
            r.fill == PANEL && r.rect.width() <= 30.0 && r.rect.height() <= 30.0
        });
        chrome_rects.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
        assert_eq!(
            chrome_rects.len(),
            3,
            "expected Minimize, Unpin, and Close buttons in pinned chrome: {chrome_rects:?}"
        );
        let minimize_rect = chrome_rects[0];
        let cmds = simulate_click(&mut app, PINNED_DEFAULT_SIZE, minimize_rect.center());
        assert!(
            cmds.iter()
                .any(|cmd| matches!(cmd, ViewportCommand::Minimized(true))),
            "clicking Minimize button should emit Minimized(true): {cmds:?}"
        );
        assert!(app.pinned, "minimizing must keep pinned mode active");
        assert!(
            !cmds.iter().any(|cmd| matches!(cmd, ViewportCommand::Close)),
            "clicking Minimize button must not emit Close: {cmds:?}"
        );
    }

    #[test]
    fn pinned_size_tracks_resizes_ignores_minimized_and_transition_frames_and_persists() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let temp_dir = std::env::temp_dir().join(format!(
            "stopwatch-pinned-size-test-{}-{nanos}",
            std::process::id()
        ));
        let state_file = temp_dir.join("state.json");

        let mut app = StopwatchApp::from_state(AppState::default(), Some(state_file.clone()));
        let ctx = egui::Context::default();
        StopwatchApp::apply_theme(&ctx);

        let run_step = |app: &mut StopwatchApp, size: [f32; 2], minimized: Option<bool>| {
            let mut raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::from(size),
                )),
                ..Default::default()
            };
            raw_input.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = minimized;
            ctx.run(raw_input, |ctx| {
                let _ = app.show_ui(ctx);
            })
        };

        // Start unpinned, then pin via toggle_pinned.
        let _ = run_step(&mut app, UNPINNED_SIZE, None);
        app.toggle_pinned(&ctx);
        assert!(app.pinned);
        assert_eq!(app.pending_pinned_size_frames, 6);

        // Stale unpinned frame size must not overwrite pinned_size.
        let _ = run_step(&mut app, UNPINNED_SIZE, None);
        assert_eq!(app.pinned_size, PINNED_DEFAULT_SIZE);

        // Once the window settles at PINNED_DEFAULT_SIZE, transition guard clears.
        let _ = run_step(&mut app, PINNED_DEFAULT_SIZE, None);
        assert_eq!(app.pending_pinned_size_frames, 0);
        assert_eq!(app.pinned_size, PINNED_DEFAULT_SIZE);

        // Resizing in pinned mode updates pinned_size and marks dirty.
        let _ = run_step(&mut app, [280.0, 170.0], None);
        assert_eq!(app.pinned_size, [280.0, 170.0]);
        assert!(app.pinned_size_dirty);

        // Minimized frames (including 0x0) must not overwrite pinned_size.
        let _ = run_step(&mut app, [0.0, 0.0], Some(true));
        assert_eq!(app.pinned_size, [280.0, 170.0]);

        // After debounce expires with pointer up, state is persisted to disk.
        app.last_pinned_resize_at = Some(Instant::now() - Duration::from_secs(1));
        let _ = run_step(&mut app, [280.0, 170.0], Some(false));
        assert!(!app.pinned_size_dirty);
        let saved = state::load_state_from(&state_file).unwrap();
        assert_eq!(saved.pinned_size, Some([280, 170]));

        // Unpinning and re-pinning restores the resized dimensions.
        app.toggle_pinned(&ctx);
        assert!(!app.pinned);
        app.toggle_pinned(&ctx);
        let re_pin_output = run_step(&mut app, [280.0, 170.0], None);
        let re_pin_cmds = &re_pin_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .unwrap()
            .commands;
        assert!(
            re_pin_cmds
                .iter()
                .any(|cmd| matches!(cmd, ViewportCommand::InnerSize(s) if *s == Vec2::new(280.0, 170.0))),
            "re-pinning should request saved InnerSize [280, 170]: {re_pin_cmds:?}"
        );

        let restored = StopwatchApp::from_state(saved, Some(state_file.clone()));
        assert_eq!(restored.pinned_size, [280.0, 170.0]);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
