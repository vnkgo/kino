use crate::core::emby::{redact_sensitive, LineLatencyResult};
use crate::core::store::{PublicServerProfile, ServerProfile};
use crate::ui::i18n::{common, format_relative_watched_compact, tr, UiLang};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    badge_pill, cinepulse_switch, frosted_dropdown_item, frosted_glass_frame,
    frosted_select_dropdown, glass_card_frame, hairline_separator, icon_circle_button, paint_icon,
    pill_button, primary_pill_button,
};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    vec2, Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin,
    Order, RichText, ScrollArea, Sense, TextEdit, Ui,
};
use egui_phosphor::regular;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerAuthTab {
    #[default]
    Password,
    Token,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerProtocol {
    #[default]
    Https,
    Http,
}

impl ServerProtocol {
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Https => "https",
            Self::Http => "http",
        }
    }

    pub fn default_port(self) -> &'static str {
        match self {
            Self::Https => "8920",
            Self::Http => "8096",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundServerItem {
    pub id: String,
    pub name: String,
    pub url: String,
    pub authenticated: bool,
    pub item_count: Option<usize>,
    pub last_watched_at: u64,
    pub server_version: String,
}

impl From<&PublicServerProfile> for BoundServerItem {
    fn from(s: &PublicServerProfile) -> Self {
        Self {
            id: s.id.clone(),
            name: s.name.clone(),
            url: s.url.clone(),
            authenticated: s.authenticated,
            item_count: None,
            last_watched_at: s.last_watched_at,
            server_version: s.server_version.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoundServerAction {
    Select(String),
    Edit(String),
    Remove(String),
}

#[derive(Debug, Clone)]
pub struct ClientPresetDef {
    pub id: &'static str,
    pub client_name: &'static str,
    pub device_name: &'static str,
    pub client_version: &'static str,
    pub user_agent: &'static str,
}

pub const CLIENT_PRESETS: &[ClientPresetDef] = &[
    ClientPresetDef {
        id: "senplayer",
        client_name: "SenPlayer",
        device_name: "Windows Desktop",
        client_version: "5.5.0",
        user_agent: "SenPlayer/5.5.0",
    },
    ClientPresetDef {
        id: "yamby",
        client_name: "Yamby",
        device_name: "Windows Desktop",
        client_version: "1.8.0",
        user_agent: "Yamby/1.8.0",
    },
    ClientPresetDef {
        id: "hills",
        client_name: "Hills",
        device_name: "Windows Desktop",
        client_version: "1.9.0",
        user_agent: "Hills/1.9.0",
    },
    ClientPresetDef {
        id: "emby_theater",
        client_name: "Emby Theater",
        device_name: "Windows Desktop",
        client_version: "3.0.20",
        user_agent: "EmbyTheater/3.0.20",
    },
    ClientPresetDef {
        id: "infuse",
        client_name: "Infuse",
        device_name: "Apple TV",
        client_version: "8.0.0",
        user_agent: "Infuse/8.0.0",
    },
];

pub fn preset_label(preset_id: &str, lang: UiLang) -> &'static str {
    match preset_id {
        "senplayer" => "SenPlayer",
        "yamby" => "Yamby",
        "hills" => "Hills",
        "emby_theater" => "Emby Theater",
        "infuse" => "Infuse",
        _ => tr(lang, "自定义", "Custom"),
    }
}

#[derive(Debug, Clone)]
pub struct ServerSaveRequest {
    pub id: Option<String>,
    pub name: String,
    pub url: String,
    pub backup_urls: Vec<String>,
    pub username: String,
    pub password: String,
    pub access_token: String,
    pub auth_tab: ServerAuthTab,
    pub client_preset: String,
    pub client_name: String,
    pub device_name: String,
    pub client_version: String,
    pub user_agent: String,
    pub proxy_url: String,
    pub allow_invalid_certs: bool,
    pub disable_transcoding: bool,
}

#[derive(Debug, Clone)]
pub struct ServerDialogState {
    pub open: bool,
    pub editing_id: Option<String>,
    pub editing_authenticated: bool,
    pub auth_tab: ServerAuthTab,
    pub protocol: ServerProtocol,
    pub name: String,
    pub url: String,
    pub host_input: String,
    pub port_input: String,
    pub backup_lines: String,
    pub username: String,
    pub password: String,
    pub access_token: String,
    pub show_password: bool,
    pub advanced_open: bool,
    pub client_preset: String,
    pub client_name: String,
    pub device_name: String,
    pub client_version: String,
    pub user_agent: String,
    pub proxy_url: String,
    pub allow_invalid_certs: bool,
    pub disable_transcoding: bool,
    pub testing: bool,
    pub testing_lines: bool,
    pub line_results: Vec<LineLatencyResult>,
    pub saving: bool,
    pub probe_msg: Option<String>,
    pub error_msg: Option<String>,
    pub pending_bound_action: Option<BoundServerAction>,
    synced_url_snapshot: String,
}

impl Default for ServerDialogState {
    fn default() -> Self {
        let p = &CLIENT_PRESETS[0];
        Self {
            open: false,
            editing_id: None,
            editing_authenticated: false,
            auth_tab: ServerAuthTab::Password,
            protocol: ServerProtocol::Https,
            name: String::new(),
            url: String::new(),
            host_input: String::new(),
            port_input: ServerProtocol::Https.default_port().to_string(),
            backup_lines: String::new(),
            username: String::new(),
            password: String::new(),
            access_token: String::new(),
            show_password: false,
            advanced_open: false,
            client_preset: p.id.to_string(),
            client_name: p.client_name.to_string(),
            device_name: p.device_name.to_string(),
            client_version: p.client_version.to_string(),
            user_agent: p.user_agent.to_string(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            testing: false,
            testing_lines: false,
            line_results: Vec::new(),
            saving: false,
            probe_msg: None,
            error_msg: None,
            pending_bound_action: None,
            synced_url_snapshot: String::new(),
        }
    }
}

fn parse_url_parts(raw_url: &str, fallback_proto: ServerProtocol) -> (ServerProtocol, String, String, String) {
    let trimmed = raw_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return (
            fallback_proto,
            String::new(),
            fallback_proto.default_port().to_string(),
            String::new(),
        );
    }

    let lower = trimmed.to_ascii_lowercase();
    let (proto, rest) = if lower.starts_with("http://") {
        (ServerProtocol::Http, &trimmed[7..])
    } else if lower.starts_with("https://") {
        (ServerProtocol::Https, &trimmed[8..])
    } else {
        (fallback_proto, trimmed)
    };

    let (authority, path_suffix) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].trim_end_matches('/').to_string()),
        None => (rest, String::new()),
    };

    let (host, port) = if authority.starts_with('[') {
        if let Some(end_bracket) = authority.find(']') {
            let h = &authority[..=end_bracket];
            let after = &authority[end_bracket + 1..];
            if let Some(p) = after.strip_prefix(':') {
                if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
                    (h.to_string(), p.to_string())
                } else {
                    (h.to_string(), String::new())
                }
            } else {
                (h.to_string(), String::new())
            }
        } else {
            (authority.to_string(), String::new())
        }
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            (h.to_string(), p.to_string())
        } else {
            (authority.to_string(), String::new())
        }
    } else {
        (authority.to_string(), String::new())
    };

    (proto, host, port, path_suffix)
}

fn compose_url(proto: ServerProtocol, host: &str, port: &str, path_suffix: &str) -> String {
    let h = host.trim().trim_end_matches('/');
    if h.is_empty() {
        return String::new();
    }
    let p = port.trim();
    let mut out = format!("{}://{}", proto.scheme(), h);
    if !p.is_empty() {
        out.push(':');
        out.push_str(p);
    }
    if !path_suffix.is_empty() {
        if !path_suffix.starts_with('/') {
            out.push('/');
        }
        out.push_str(path_suffix);
    }
    out
}

impl ServerDialogState {
    pub fn open_add(&mut self) {
        *self = Self::default();
        self.open = true;
    }

    pub fn prepare_add_page(&mut self) {
        self.editing_id = None;
        self.editing_authenticated = false;
        self.error_msg = None;
        self.probe_msg = None;
        self.sync_fields_if_url_changed();
    }

    pub fn open_edit(&mut self, srv: &PublicServerProfile) {
        self.open = true;
        self.editing_id = Some(srv.id.clone());
        self.editing_authenticated = srv.authenticated;
        self.auth_tab = ServerAuthTab::Password;
        self.name = srv.name.clone();
        self.url = srv.url.clone();
        self.sync_fields_from_url();
        self.backup_lines = srv.backup_urls.join("\n");
        self.username = srv.username.clone();
        self.password.clear();
        self.access_token.clear();
        self.show_password = false;
        self.advanced_open = false;
        self.client_preset = if srv.client_preset.trim().is_empty() {
            "senplayer".to_string()
        } else {
            srv.client_preset.clone()
        };
        self.client_name = if srv.client_name.trim().is_empty() {
            "SenPlayer".to_string()
        } else {
            srv.client_name.clone()
        };
        self.device_name = if srv.device_name.trim().is_empty() {
            "Windows Desktop".to_string()
        } else {
            srv.device_name.clone()
        };
        self.client_version = if srv.client_version.trim().is_empty() {
            "5.5.0".to_string()
        } else {
            srv.client_version.clone()
        };
        self.user_agent = if srv.user_agent.trim().is_empty() {
            "SenPlayer/5.5.0".to_string()
        } else {
            srv.user_agent.clone()
        };
        self.proxy_url = srv.proxy_url.clone();
        self.allow_invalid_certs = srv.allow_invalid_certs;
        self.disable_transcoding = srv.disable_transcoding;
        self.testing = false;
        self.testing_lines = false;
        self.line_results.clear();
        self.saving = false;
        self.probe_msg = None;
        self.error_msg = None;
        self.pending_bound_action = None;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn take_pending_bound_action(&mut self) -> Option<BoundServerAction> {
        self.pending_bound_action.take()
    }

    pub fn sync_fields_from_url(&mut self) {
        let trimmed = self.url.trim();
        if trimmed.is_empty() {
            self.host_input.clear();
            if self.port_input.trim().is_empty() {
                self.port_input = self.protocol.default_port().to_string();
            }
            self.synced_url_snapshot.clear();
            return;
        }
        let (proto, host, port, _) = parse_url_parts(trimmed, self.protocol);
        self.protocol = proto;
        self.host_input = host;
        self.port_input = port;
        self.synced_url_snapshot = self.url.clone();
    }

    fn sync_fields_if_url_changed(&mut self) {
        if self.url != self.synced_url_snapshot {
            self.sync_fields_from_url();
        }
    }

    pub fn sync_url_from_fields(&mut self) {
        let host_trimmed = self.host_input.trim();
        if host_trimmed.is_empty() {
            self.url.clear();
            self.synced_url_snapshot.clear();
            return;
        }

        let lower_host = host_trimmed.to_ascii_lowercase();
        if lower_host.starts_with("http://") || lower_host.starts_with("https://") {
            let (proto, host, port, path) = parse_url_parts(host_trimmed, self.protocol);
            self.protocol = proto;
            self.host_input = host;
            if !port.is_empty() {
                self.port_input = port;
            }
            self.url = compose_url(self.protocol, &self.host_input, &self.port_input, &path);
            self.synced_url_snapshot = self.url.clone();
            return;
        }

        let (_, _, _, existing_path) = parse_url_parts(&self.url, self.protocol);
        self.url = compose_url(
            self.protocol,
            &self.host_input,
            &self.port_input,
            &existing_path,
        );
        self.synced_url_snapshot = self.url.clone();
    }

    pub fn set_protocol(&mut self, proto: ServerProtocol) {
        self.protocol = proto;
        self.port_input = proto.default_port().to_string();
        if !self.host_input.trim().is_empty() {
            self.sync_url_from_fields();
        }
    }

    pub fn apply_quick_template(&mut self, name: &str, url: &str) {
        self.name = name.to_string();
        self.url = url.to_string();
        self.sync_fields_from_url();
        self.probe_msg = None;
        self.error_msg = None;
    }

    pub fn apply_preset(&mut self, preset_id: &str) {
        self.client_preset = preset_id.to_string();
        if let Some(p) = CLIENT_PRESETS.iter().find(|c| c.id == preset_id) {
            self.client_name = p.client_name.to_string();
            self.device_name = p.device_name.to_string();
            self.client_version = p.client_version.to_string();
            self.user_agent = p.user_agent.to_string();
        }
    }

    pub fn collect_candidate_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let primary = self.url.trim().trim_end_matches('/').to_string();
        if !primary.is_empty() {
            seen.push(primary.to_ascii_lowercase());
            out.push(primary);
        }
        for line in self.backup_lines.lines() {
            let trimmed = line.trim().trim_end_matches('/').to_string();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                out.push(trimmed);
            }
        }
        out
    }

    pub fn build_probe_profile(&self, line_url: &str) -> ServerProfile {
        ServerProfile {
            id: self
                .editing_id
                .clone()
                .unwrap_or_else(|| "probe-temp".to_string()),
            name: self.name.trim().to_string(),
            url: line_url.trim().trim_end_matches('/').to_string(),
            backup_urls: Vec::new(),
            username: self.username.trim().to_string(),
            user_id: String::new(),
            access_token: if self.auth_tab == ServerAuthTab::Token {
                self.access_token.trim().to_string()
            } else {
                String::new()
            },
            device_id: "nerv-probe".to_string(),
            client_preset: self.client_preset.clone(),
            client_name: self.client_name.trim().to_string(),
            device_name: self.device_name.trim().to_string(),
            client_version: self.client_version.trim().to_string(),
            user_agent: self.user_agent.trim().to_string(),
            proxy_url: self.proxy_url.trim().to_string(),
            allow_invalid_certs: self.allow_invalid_certs,
            disable_transcoding: self.disable_transcoding,
            server_version: String::new(),
            last_connected_at: 0,
            last_watched_at: 0,
        }
    }

    pub fn build_save_request(&self) -> ServerSaveRequest {
        let backup_urls: Vec<String> = self
            .backup_lines
            .lines()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .collect();
        ServerSaveRequest {
            id: self.editing_id.clone(),
            name: self.name.trim().to_string(),
            url: self.url.trim().trim_end_matches('/').to_string(),
            backup_urls,
            username: self.username.trim().to_string(),
            password: if self.auth_tab == ServerAuthTab::Password {
                self.password.clone()
            } else {
                String::new()
            },
            access_token: if self.auth_tab == ServerAuthTab::Token {
                self.access_token.trim().to_string()
            } else {
                String::new()
            },
            auth_tab: self.auth_tab,
            client_preset: self.client_preset.clone(),
            client_name: if self.client_name.trim().is_empty() {
                "SenPlayer".to_string()
            } else {
                self.client_name.trim().to_string()
            },
            device_name: if self.device_name.trim().is_empty() {
                "Windows Desktop".to_string()
            } else {
                self.device_name.trim().to_string()
            },
            client_version: if self.client_version.trim().is_empty() {
                "5.5.0".to_string()
            } else {
                self.client_version.trim().to_string()
            },
            user_agent: if self.user_agent.trim().is_empty() {
                "SenPlayer/5.5.0".to_string()
            } else {
                self.user_agent.trim().to_string()
            },
            proxy_url: self.proxy_url.trim().to_string(),
            allow_invalid_certs: self.allow_invalid_certs,
            disable_transcoding: self.disable_transcoding,
        }
    }

    pub fn apply_fastest_line(&mut self) -> Option<u64> {
        let fastest = self
            .line_results
            .iter()
            .filter(|r| r.ok)
            .min_by_key(|r| r.latency_ms)
            .cloned()?;
        let all = self.collect_candidate_lines();
        let fastest_key = fastest.url.trim().trim_end_matches('/').to_ascii_lowercase();
        let remaining: Vec<String> = all
            .into_iter()
            .filter(|u| u.to_ascii_lowercase() != fastest_key)
            .collect();
        self.url = fastest.url.clone();
        self.backup_lines = remaining.join("\n");
        self.sync_fields_from_url();
        Some(fastest.latency_ms)
    }
}

#[derive(Debug, Clone)]
pub enum ServerDialogAction {
    None,
    ProbeServer(ServerProfile),
    TestRoutes(Vec<ServerProfile>),
    SaveAndConnect(ServerSaveRequest),
    AppliedFastest(u64),
    Close,
}

fn display_host_label(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (_, host, port, _) = parse_url_parts(trimmed, ServerProtocol::Https);
    if host.is_empty() {
        redact_sensitive(trimmed)
    } else if port.is_empty() {
        redact_sensitive(&host)
    } else {
        redact_sensitive(&format!("{host}:{port}"))
    }
}

fn cinepulse_text_input(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    monospace: bool,
    password: bool,
    show_eye: Option<&mut bool>,
) -> bool {
    let focus_id = ui.make_persistent_id(("cp_input_focus", id_salt));
    let was_focused = ui
        .ctx()
        .data_mut(|d| d.get_temp::<bool>(focus_id).unwrap_or(false));

    let mut changed = false;
    let mut is_focused = false;

    let frame_resp = Frame::new()
        .fill(tokens.surface)
        .stroke(Stroke::new(
            1.0,
            if was_focused {
                tokens.primary
            } else {
                tokens.border
            },
        ))
        .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().button_padding = egui::Vec2::ZERO;
            ui.spacing_mut().interact_size.y = 22.0;
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_height(22.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                let eye_reserve = if show_eye.is_some() { 24.0 } else { 0.0 };
                let input_w = (ui.available_width() - eye_reserve).max(48.0);
                let mut te = TextEdit::singleline(value)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .hint_text(RichText::new(hint).color(tokens.tertiary))
                    .text_color(tokens.text)
                    .password(password)
                    .desired_width(input_w);
                if monospace {
                    te = te.font(FontId::new(13.5, FontFamily::Monospace));
                } else {
                    te = te.font(FontId::proportional(14.0));
                }
                let resp = ui.add(te);
                changed = resp.changed();
                is_focused = resp.has_focus();

                if let Some(show_flag) = show_eye {
                    let glyph = if *show_flag {
                        regular::EYE_SLASH
                    } else {
                        regular::EYE
                    };
                    let (eye_rect, eye_resp) =
                        ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    let eye_resp = eye_resp.on_hover_cursor(CursorIcon::PointingHand);
                    if ui.is_rect_visible(eye_rect) {
                        let col = if *show_flag || eye_resp.hovered() {
                            tokens.primary
                        } else {
                            tokens.muted
                        };
                        paint_icon(ui, eye_rect.center(), glyph, 15.0, col);
                    }
                    if eye_resp.clicked() {
                        *show_flag = !*show_flag;
                    }
                }
            });
        });

    if was_focused && ui.is_rect_visible(frame_resp.response.rect) {
        crate::ui::widgets::paint_focus_ring(ui, frame_resp.response.rect, radii::DEFAULT, tokens);
    }

    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            Id::unique(("test_cp_input_rect", id_salt)),
            frame_resp.response.rect,
        );
    });
    #[cfg(not(test))]
    let _ = &frame_resp;

    if is_focused != was_focused {
        ui.ctx().data_mut(|d| d.insert_temp(focus_id, is_focused));
    }
    changed
}

fn render_protocol_selector(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut ServerDialogState,
) {
    ui.label(typography::label_lg(
        tr(lang, "连接协议", "Protocol"),
        tokens.text,
    ));
    ui.add_space(4.0);

    let avail_w = ui.available_width().max(200.0);
    let gap = spacing::GUTTER_SM;
    let btn_w = ((avail_w - gap) * 0.5).max(96.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let items = [
            (
                ServerProtocol::Https,
                regular::LOCK,
                tr(lang, "HTTPS 安全连接", "HTTPS Secure"),
            ),
            (
                ServerProtocol::Http,
                regular::GLOBE,
                tr(lang, "HTTP 局域网直连", "HTTP Direct LAN"),
            ),
        ];

        for (proto, icon, label) in items {
            let active = state.protocol == proto;
            let (rect, resp) = ui.allocate_exact_size(vec2(btn_w, 38.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let bg = if active {
                    tokens.surface_highest
                } else if resp.hovered() {
                    tokens.surface_high
                } else {
                    tokens.surface
                };
                let border = if active {
                    Stroke::new(1.5, tokens.primary)
                } else if resp.hovered() {
                    Stroke::new(1.0, tokens.border_strong)
                } else {
                    Stroke::new(1.0, tokens.border)
                };
                p.rect(
                    rect,
                    CornerRadius::same(radii::DEFAULT as u8),
                    bg,
                    border,
                    StrokeKind::Inside,
                );

                let icon_col = if active { tokens.primary } else { tokens.muted };
                let text_col = if active || resp.hovered() {
                    tokens.text
                } else {
                    tokens.muted
                };
                let content = format!("{icon}  {label}");
                let galley = p.layout_no_wrap(
                    content,
                    FontId::proportional(13.5),
                    text_col,
                );
                let start_x = rect.center().x - galley.size().x * 0.5;
                let text_y = rect.center().y - galley.size().y * 0.5;
                // Paint icon in accent/muted color then full text smoothly
                let icon_galley = p.layout_no_wrap(
                    icon.to_string(),
                    FontId::proportional(14.0),
                    icon_col,
                );
                let label_galley = p.layout_no_wrap(
                    label.to_string(),
                    FontId::proportional(13.5),
                    text_col,
                );
                let combined_w = icon_galley.size().x + 6.0 + label_galley.size().x;
                let combined_x = (rect.center().x - combined_w * 0.5).max(rect.min.x + 8.0);
                let _ = start_x;
                let _ = text_y;
                p.galley(
                    egui::pos2(combined_x, rect.center().y - icon_galley.size().y * 0.5),
                    icon_galley,
                    icon_col,
                );
                p.galley(
                    egui::pos2(
                        combined_x + (combined_w - label_galley.size().x),
                        rect.center().y - label_galley.size().y * 0.5,
                    ),
                    label_galley,
                    text_col,
                );
            }

            if resp.clicked() && !active {
                state.set_protocol(proto);
            }
        }
    });
}

fn render_status_banners(ui: &mut Ui, tokens: &ThemeTokens, lang: UiLang, state: &ServerDialogState) {
    if let Some(ref msg) = state.probe_msg {
        let safe_msg = redact_sensitive(msg);
        Frame::new()
            .fill(tokens.surface_high)
            .stroke(Stroke::new(1.0, tokens.secondary.gamma_multiply(0.6)))
            .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot_rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 4.0, tokens.secondary);
                    ui.add(
                        egui::Label::new(
                            RichText::new(safe_msg).size(12.5).color(tokens.text),
                        )
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(typography::label_sm(
                            tr(lang, "直连可用", "Direct Ready"),
                            tokens.secondary,
                        ));
                    });
                });
            });
    }

    if let Some(ref err) = state.error_msg {
        let safe_err = redact_sensitive(err);
        Frame::new()
            .fill(tokens.danger.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, tokens.danger.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(regular::WARNING)
                            .size(14.5)
                            .color(tokens.danger),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(safe_err).size(12.5).color(tokens.danger_text),
                        )
                        .wrap(),
                    );
                });
            });
    }
}

fn render_advanced_options(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    id_prefix: &str,
    state: &mut ServerDialogState,
    action: &mut ServerDialogAction,
) {
    let toggle_w = ui.available_width().max(160.0);
    let (toggle_rect, toggle_resp) = ui.allocate_exact_size(vec2(toggle_w, 34.0), Sense::click());
    let toggle_resp = toggle_resp.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(toggle_rect) {
        let p = ui.painter();
        let bg = if toggle_resp.hovered() || state.advanced_open {
            tokens.surface
        } else {
            tokens.well
        };
        p.rect(
            toggle_rect,
            CornerRadius::same(radii::DEFAULT as u8),
            bg,
            Stroke::new(1.0, tokens.border),
            StrokeKind::Inside,
        );
        let title_col = if state.advanced_open || toggle_resp.hovered() {
            tokens.text
        } else {
            tokens.muted
        };
        let label = format!(
            "{}  {}",
            regular::SLIDERS_HORIZONTAL,
            tr(
                lang,
                "高级选项（伪装预设 / 代理 / 备用线路 / TLS）",
                "Advanced Options (Preset / Proxy / Backup URLs / TLS)",
            )
        );
        let text_galley = p.layout_no_wrap(label, FontId::proportional(12.5), title_col);
        p.galley(
            egui::pos2(
                toggle_rect.min.x + 12.0,
                toggle_rect.center().y - text_galley.size().y * 0.5,
            ),
            text_galley,
            title_col,
        );
        let caret = if state.advanced_open {
            regular::CARET_UP
        } else {
            regular::CARET_DOWN
        };
        let caret_galley = p.layout_no_wrap(caret.to_string(), FontId::proportional(13.0), tokens.muted);
        p.galley(
            egui::pos2(
                toggle_rect.max.x - 22.0,
                toggle_rect.center().y - caret_galley.size().y * 0.5,
            ),
            caret_galley,
            tokens.muted,
        );
    }
    if toggle_resp.clicked() {
        state.advanced_open = !state.advanced_open;
    }

    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(Id::unique(("test_adv_toggle_rect", id_prefix)), toggle_rect);
    });

    if !state.advanced_open {
        return;
    }

    Frame::new()
        .fill(tokens.well)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(radii::MD as u8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;

            // Direct Full URL sync field
            ui.vertical(|ui| {
                ui.label(typography::body_sm(
                    tr(
                        lang,
                        "完整服务器 URL（与上方协议/地址/端口双向同步）",
                        "Full Server URL (synced with protocol/host/port)",
                    ),
                    tokens.muted,
                ));
                ui.add_space(3.0);
                if cinepulse_text_input(
                    ui,
                    tokens,
                    &format!("{id_prefix}_adv_full_url"),
                    &mut state.url,
                    "https://emby.example.com:8920",
                    true,
                    false,
                    None,
                ) {
                    state.sync_fields_from_url();
                }
            });

            // Client identity header
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{}  {}",
                        regular::SHIELD_CHECK,
                        tr(lang, "客户端标识与直链设置", "Client Identity & Proxy")
                    ))
                    .size(12.5)
                    .strong()
                    .color(tokens.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    badge_pill(
                        ui,
                        tokens.surface,
                        tokens.muted,
                        tr(lang, "固定设备号 · 防多端误判", "Stable DeviceId"),
                    );
                });
            });

            // Preset + HTTP Proxy
            let wide = ui.available_width() >= 440.0;
            if wide {
                let avail_w = ui.available_width();
                let gap = 12.0_f32;
                let left_w = ((avail_w - gap) * 0.5).floor();
                let right_w = (avail_w - gap - left_w).max(120.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(
                        vec2(left_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(left_w);
                            ui.label(typography::body_sm(
                                tr(lang, "客户端伪装预设", "Client Preset"),
                                tokens.muted,
                            ));
                            ui.add_space(3.0);
                            let selected_lbl = preset_label(&state.client_preset, lang);
                            frosted_select_dropdown(
                                ui,
                                format!("{id_prefix}_srv_client_preset"),
                                selected_lbl,
                                left_w,
                                38.0,
                                false,
                                tokens,
                                |ui| {
                                    for p in CLIENT_PRESETS {
                                        if frosted_dropdown_item(
                                            ui,
                                            state.client_preset == p.id,
                                            p.client_name,
                                            tokens,
                                        )
                                        .clicked()
                                        {
                                            state.apply_preset(p.id);
                                        }
                                    }
                                    if frosted_dropdown_item(
                                        ui,
                                        state.client_preset == "custom",
                                        tr(lang, "自定义", "Custom"),
                                        tokens,
                                    )
                                    .clicked()
                                    {
                                        state.client_preset = "custom".to_string();
                                    }
                                },
                            );
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        vec2(right_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(right_w);
                            ui.label(typography::body_sm(
                                tr(
                                    lang,
                                    "独立代理（同时作用于 MPV）",
                                    "HTTP Proxy (also used by MPV)",
                                ),
                                tokens.muted,
                            ));
                            ui.add_space(3.0);
                            cinepulse_text_input(
                                ui,
                                tokens,
                                &format!("{id_prefix}_adv_proxy"),
                                &mut state.proxy_url,
                                "http://127.0.0.1:7890",
                                true,
                                false,
                                None,
                            );
                        },
                    );
                });
            } else {
                ui.label(typography::body_sm(
                    tr(lang, "客户端伪装预设", "Client Preset"),
                    tokens.muted,
                ));
                let selected_lbl = preset_label(&state.client_preset, lang);
                let combo_w = ui.available_width().max(120.0);
                frosted_select_dropdown(
                    ui,
                    format!("{id_prefix}_srv_client_preset_narrow"),
                    selected_lbl,
                    combo_w,
                    34.0,
                    false,
                    tokens,
                    |ui| {
                        for p in CLIENT_PRESETS {
                            if frosted_dropdown_item(
                                ui,
                                state.client_preset == p.id,
                                p.client_name,
                                tokens,
                            )
                            .clicked()
                            {
                                state.apply_preset(p.id);
                            }
                        }
                        if frosted_dropdown_item(
                            ui,
                            state.client_preset == "custom",
                            tr(lang, "自定义", "Custom"),
                            tokens,
                        )
                        .clicked()
                        {
                            state.client_preset = "custom".to_string();
                        }
                    },
                );
                ui.label(typography::body_sm(
                    tr(
                        lang,
                        "独立代理（同时作用于 MPV）",
                        "HTTP Proxy (also used by MPV)",
                    ),
                    tokens.muted,
                ));
                cinepulse_text_input(
                    ui,
                    tokens,
                    &format!("{id_prefix}_adv_proxy_narrow"),
                    &mut state.proxy_url,
                    "http://127.0.0.1:7890",
                    true,
                    false,
                    None,
                );
            }

            // Custom identity fields
            {
                let avail_w = ui.available_width();
                let gap = 12.0_f32;
                let left_w = ((avail_w - gap) * 0.5).floor();
                let right_w = (avail_w - gap - left_w).max(120.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(
                        vec2(left_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(left_w);
                            ui.label(typography::body_sm(
                                tr(lang, "Client 名称", "Client Name"),
                                tokens.muted,
                            ));
                            ui.add_space(2.0);
                            if cinepulse_text_input(
                                ui,
                                tokens,
                                &format!("{id_prefix}_adv_client_name"),
                                &mut state.client_name,
                                "SenPlayer",
                                false,
                                false,
                                None,
                            ) {
                                state.client_preset = "custom".to_string();
                            }
                            ui.add_space(6.0);
                            ui.label(typography::body_sm(
                                tr(lang, "Device 设备名", "Device Name"),
                                tokens.muted,
                            ));
                            ui.add_space(2.0);
                            if cinepulse_text_input(
                                ui,
                                tokens,
                                &format!("{id_prefix}_adv_device_name"),
                                &mut state.device_name,
                                "Windows Desktop",
                                false,
                                false,
                                None,
                            ) {
                                state.client_preset = "custom".to_string();
                            }
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        vec2(right_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(right_w);
                            ui.label(typography::body_sm(
                                tr(lang, "Version 版本", "Client Version"),
                                tokens.muted,
                            ));
                            ui.add_space(2.0);
                            if cinepulse_text_input(
                                ui,
                                tokens,
                                &format!("{id_prefix}_adv_client_ver"),
                                &mut state.client_version,
                                "5.5.0",
                                true,
                                false,
                                None,
                            ) {
                                state.client_preset = "custom".to_string();
                            }
                            ui.add_space(6.0);
                            ui.label(typography::body_sm("User-Agent", tokens.muted));
                            ui.add_space(2.0);
                            if cinepulse_text_input(
                                ui,
                                tokens,
                                &format!("{id_prefix}_adv_ua"),
                                &mut state.user_agent,
                                "SenPlayer/5.5.0",
                                true,
                                false,
                                None,
                            ) {
                                state.client_preset = "custom".to_string();
                            }
                        },
                    );
                });
            }

            // Backup URLs + route probe
            ui.horizontal_wrapped(|ui| {
                ui.label(typography::body_sm(
                    tr(
                        lang,
                        "备用线路列表（每行一个 URL，支持 5xx 自动故障切换）",
                        "Backup URLs (one per line, auto-failover on 5xx)",
                    ),
                    tokens.muted,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let candidates = state.collect_candidate_lines();
                    let test_lbl = if state.testing_lines {
                        tr(lang, "测速中…", "Testing…")
                    } else {
                        tr(lang, "测速线路", "Test Routes")
                    };
                    if ui
                        .add_enabled(
                            !state.testing_lines && !candidates.is_empty(),
                            egui::Button::new(
                                RichText::new(format!("{}  {test_lbl}", regular::PULSE))
                                    .size(11.5)
                                    .color(tokens.text),
                            )
                            .fill(tokens.surface_high)
                            .stroke(Stroke::new(1.0, tokens.border))
                            .corner_radius(CornerRadius::same(14)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        state.testing_lines = true;
                        state.error_msg = None;
                        let profiles: Vec<ServerProfile> = candidates
                            .iter()
                            .map(|u| state.build_probe_profile(u))
                            .collect();
                        *action = ServerDialogAction::TestRoutes(profiles);
                    }

                    if state.line_results.iter().any(|r| r.ok)
                        && pill_button(
                            ui,
                            tokens,
                            Some(regular::CHECK_CIRCLE),
                            tr(lang, "应用最快线路", "Use Fastest"),
                            true,
                        )
                        .clicked()
                    {
                        if let Some(ms) = state.apply_fastest_line() {
                            *action = ServerDialogAction::AppliedFastest(ms);
                        }
                    }
                });
            });

            Frame::new()
                .fill(tokens.surface)
                .stroke(Stroke::new(1.0, tokens.border))
                .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut state.backup_lines)
                            .frame(Frame::NONE)
                            .desired_rows(3)
                            .font(FontId::new(12.5, FontFamily::Monospace))
                            .text_color(tokens.text)
                            .hint_text(
                                RichText::new(
                                    "https://cf-line.example.com\nhttps://hk-line.example.com",
                                )
                                .color(tokens.tertiary),
                            )
                            .desired_width(f32::INFINITY),
                    );
                });

            if !state.line_results.is_empty() {
                Frame::new()
                    .fill(tokens.surface)
                    .stroke(Stroke::new(1.0, tokens.border))
                    .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for lr in &state.line_results {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(redact_sensitive(&lr.url))
                                            .size(11.5)
                                            .monospace()
                                            .color(tokens.muted),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if lr.ok {
                                        badge_pill(
                                            ui,
                                            tokens.success.gamma_multiply(0.18),
                                            tokens.success,
                                            &format!("{} ms", lr.latency_ms),
                                        );
                                    } else {
                                        let err_txt = redact_sensitive(
                                            lr.error
                                                .as_deref()
                                                .unwrap_or(tr(lang, "连接失败", "Failed")),
                                        );
                                        badge_pill(
                                            ui,
                                            tokens.danger.gamma_multiply(0.18),
                                            tokens.danger,
                                            &err_txt,
                                        );
                                    }
                                });
                            });
                        }
                    });
            }

            // Switches: Disable Transcoding + Self-Signed TLS
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                ui.horizontal(|ui| {
                    cinepulse_switch(
                        ui,
                        tokens,
                        format!("{id_prefix}_srv_disable_transcoding"),
                        &mut state.disable_transcoding,
                    );
                    ui.label(typography::body_sm(
                        tr(
                            lang,
                            "禁用服务端转码（纯原画直连）",
                            "Disable Transcoding (DirectPlay)",
                        ),
                        tokens.text,
                    ));
                });
                ui.horizontal(|ui| {
                    cinepulse_switch(
                        ui,
                        tokens,
                        format!("{id_prefix}_srv_allow_invalid_certs"),
                        &mut state.allow_invalid_certs,
                    );
                    ui.label(typography::body_sm(
                        tr(lang, "忽略自签证书", "Allow Self-Signed TLS"),
                        tokens.text,
                    ));
                });
            });
        });
}

fn render_connection_form_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut ServerDialogState,
    action: &mut ServerDialogAction,
) {
    glass_card_frame(tokens, radii::LG).show(ui, |ui| {
        Frame::new().inner_margin(Margin::same(24)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 14.0;

            // Card Header
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(regular::HARD_DRIVES)
                        .size(18.0)
                        .color(tokens.primary),
                );
                ui.label(typography::headline_md(
                    tr(lang, "服务器连接信息", "Server Connection"),
                    tokens.text,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(typography::label_sm(
                        tr(lang, "支持 Emby 4.7+", "Emby 4.7+"),
                        tokens.muted,
                    ));
                    if state.editing_id.is_some() {
                        badge_pill(
                            ui,
                            tokens.active_bg,
                            tokens.primary,
                            tr(lang, "编辑模式", "Editing"),
                        );
                    }
                });
            });

            // Server Name
            ui.vertical(|ui| {
                ui.label(typography::label_lg(
                    tr(lang, "服务器名称", "Server Name"),
                    tokens.text,
                ));
                ui.add_space(4.0);
                cinepulse_text_input(
                    ui,
                    tokens,
                    "page_srv_name",
                    &mut state.name,
                    tr(
                        lang,
                        "例如：Home NAS 或 4K 原盘库",
                        "e.g. Home NAS or 4K Library",
                    ),
                    false,
                    false,
                    None,
                );
            });

            // Protocol Pills
            ui.vertical(|ui| {
                render_protocol_selector(ui, tokens, lang, state);
            });

            // Host & Port
            let wide_host_row = ui.available_width() >= 420.0;
            if wide_host_row {
                let avail_w = ui.available_width();
                let gap = 12.0_f32;
                let port_w = ((avail_w - gap) * 0.28).clamp(96.0, 148.0).floor();
                let host_w = (avail_w - gap - port_w).max(160.0);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(
                        vec2(host_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(host_w);
                            ui.label(typography::label_lg(
                                tr(lang, "服务器地址", "Server Address"),
                                tokens.text,
                            ));
                            ui.add_space(4.0);
                            if cinepulse_text_input(
                                ui,
                                tokens,
                                "page_srv_host",
                                &mut state.host_input,
                                tr(lang, "IP 地址或域名", "IP address or hostname"),
                                false,
                                false,
                                None,
                            ) {
                                state.sync_url_from_fields();
                            }
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        vec2(port_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(port_w);
                            ui.label(typography::label_lg(
                                tr(lang, "端口", "Port"),
                                tokens.text,
                            ));
                            ui.add_space(4.0);
                            if cinepulse_text_input(
                                ui,
                                tokens,
                                "page_srv_port",
                                &mut state.port_input,
                                state.protocol.default_port(),
                                true,
                                false,
                                None,
                            ) {
                                state.sync_url_from_fields();
                            }
                        },
                    );
                });
            } else {
                ui.vertical(|ui| {
                    ui.label(typography::label_lg(
                        tr(lang, "服务器地址", "Server Address"),
                        tokens.text,
                    ));
                    ui.add_space(4.0);
                    if cinepulse_text_input(
                        ui,
                        tokens,
                        "page_srv_host_narrow",
                        &mut state.host_input,
                        tr(lang, "IP 地址或域名", "IP address or hostname"),
                        false,
                        false,
                        None,
                    ) {
                        state.sync_url_from_fields();
                    }
                    ui.add_space(8.0);
                    ui.label(typography::label_lg(
                        tr(lang, "端口", "Port"),
                        tokens.text,
                    ));
                    ui.add_space(4.0);
                    if cinepulse_text_input(
                        ui,
                        tokens,
                        "page_srv_port_narrow",
                        &mut state.port_input,
                        state.protocol.default_port(),
                        true,
                        false,
                        None,
                    ) {
                        state.sync_url_from_fields();
                    }
                });
            }

            // Auth Mode Switcher
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::KEY),
                    tr(lang, "账号密码登录", "Username & Password"),
                    state.auth_tab == ServerAuthTab::Password,
                )
                .clicked()
                {
                    state.auth_tab = ServerAuthTab::Password;
                }
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::SHIELD_CHECK),
                    "API Key / Token",
                    state.auth_tab == ServerAuthTab::Token,
                )
                .clicked()
                {
                    state.auth_tab = ServerAuthTab::Token;
                }
            });

            // Credentials
            match state.auth_tab {
                ServerAuthTab::Password => {
                    let pw_label = if state.editing_authenticated {
                        tr(
                            lang,
                            "密码（留空保持不变）",
                            "Password (leave blank to keep)",
                        )
                    } else {
                        tr(lang, "密码", "Password")
                    };
                    if ui.available_width() >= 420.0 {
                        let avail_w = ui.available_width();
                        let gap = 12.0_f32;
                        let col_w = ((avail_w - gap) * 0.5).floor();
                        let right_w = (avail_w - gap - col_w).max(120.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui_with_layout(
                                vec2(col_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(col_w);
                                    ui.label(typography::label_lg(
                                        tr(lang, "Emby 用户名", "Emby Username"),
                                        tokens.text,
                                    ));
                                    ui.add_space(4.0);
                                    cinepulse_text_input(
                                        ui,
                                        tokens,
                                        "page_srv_user",
                                        &mut state.username,
                                        tr(lang, "Emby 账号名", "Emby username"),
                                        false,
                                        false,
                                        None,
                                    );
                                },
                            );
                            ui.add_space(gap);
                            ui.allocate_ui_with_layout(
                                vec2(right_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(right_w);
                                    ui.label(typography::label_lg(pw_label, tokens.text));
                                    ui.add_space(4.0);
                                    let mut show_pw = state.show_password;
                                    cinepulse_text_input(
                                        ui,
                                        tokens,
                                        "page_srv_pass",
                                        &mut state.password,
                                        "••••••••",
                                        false,
                                        !show_pw,
                                        Some(&mut show_pw),
                                    );
                                    state.show_password = show_pw;
                                },
                            );
                        });
                    } else {
                        ui.vertical(|ui| {
                            ui.label(typography::label_lg(
                                tr(lang, "Emby 用户名", "Emby Username"),
                                tokens.text,
                            ));
                            ui.add_space(4.0);
                            cinepulse_text_input(
                                ui,
                                tokens,
                                "page_srv_user_narrow",
                                &mut state.username,
                                tr(lang, "Emby 账号名", "Emby username"),
                                false,
                                false,
                                None,
                            );
                            ui.add_space(8.0);
                            ui.label(typography::label_lg(pw_label, tokens.text));
                            ui.add_space(4.0);
                            let mut show_pw = state.show_password;
                            cinepulse_text_input(
                                ui,
                                tokens,
                                "page_srv_pass_narrow",
                                &mut state.password,
                                "••••••••",
                                false,
                                !show_pw,
                                Some(&mut show_pw),
                            );
                            state.show_password = show_pw;
                        });
                    }
                }
                ServerAuthTab::Token => {
                    ui.vertical(|ui| {
                        ui.label(typography::label_lg(
                            "X-Emby-Token / API Key",
                            tokens.text,
                        ));
                        ui.add_space(4.0);
                        let mut show_tok = state.show_password;
                        cinepulse_text_input(
                            ui,
                            tokens,
                            "page_srv_token",
                            &mut state.access_token,
                            tr(
                                lang,
                                "填入现有 Token（留空沿用已保存凭据）",
                                "Paste token (leave blank to keep saved)",
                            ),
                            true,
                            !show_tok,
                            Some(&mut show_tok),
                        );
                        state.show_password = show_tok;
                    });
                }
            }

            // Collapsible Advanced Options
            render_advanced_options(ui, tokens, lang, "page", state, action);

            // Probe / Error Banners
            render_status_banners(ui, tokens, lang, state);

            // Form Action Buttons
            ui.horizontal_wrapped(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let submit_lbl = if state.saving {
                        tr(lang, "连接并同步中…", "Connecting & Syncing…")
                    } else if state.editing_id.is_some() {
                        tr(lang, "保存修改并同步", "Save & Sync Library")
                    } else {
                        tr(lang, "连接并同步媒体库", "Connect & Sync Library")
                    };
                    if ui
                        .add_enabled_ui(
                            !state.saving && !state.url.trim().is_empty(),
                            |ui| {
                                primary_pill_button(
                                    ui,
                                    tokens,
                                    Some(regular::PLUGS_CONNECTED),
                                    submit_lbl,
                                )
                            },
                        )
                        .inner
                        .clicked()
                    {
                        state.saving = true;
                        state.error_msg = None;
                        *action = ServerDialogAction::SaveAndConnect(state.build_save_request());
                    }

                    let test_lbl = if state.testing {
                        tr(lang, "探测中…", "Testing…")
                    } else {
                        tr(lang, "测试连接", "Test Connection")
                    };
                    let test_btn = ui.add_enabled(
                        !state.testing && !state.url.trim().is_empty(),
                        egui::Button::new(
                            RichText::new(format!("{}  {test_lbl}", regular::WIFI_HIGH))
                                .size(13.0)
                                .strong()
                                .color(tokens.text),
                        )
                        .fill(tokens.surface_high)
                        .stroke(Stroke::new(1.0, tokens.border))
                        .corner_radius(CornerRadius::same(18))
                        .min_size(vec2(108.0, 36.0)),
                    );
                    if test_btn.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        state.testing = true;
                        state.probe_msg = None;
                        state.error_msg = None;
                        *action = ServerDialogAction::ProbeServer(
                            state.build_probe_profile(&state.url),
                        );
                    }
                });
            });
        });
    });
}

fn render_lan_templates_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut ServerDialogState,
) {
    glass_card_frame(tokens, radii::LG).show(ui, |ui| {
        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 12.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(regular::WIFI_HIGH)
                        .size(17.0)
                        .color(tokens.secondary),
                );
                ui.label(typography::headline_md(
                    tr(lang, "局域网与快速模板", "LAN & Quick Templates"),
                    tokens.text,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(typography::label_sm(
                        tr(lang, "本地模板", "Local Presets"),
                        tokens.secondary,
                    ));
                });
            });

            // Honest empty LAN discovery notice (zero fake NAS entries, zero UDP socket bloat)
            Frame::new()
                .fill(tokens.well)
                .stroke(Stroke::new(1.0, tokens.border))
                .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(typography::body_sm(
                        tr(
                            lang,
                            "当前未启用 UDP 局域网广播发现；请手动填写服务器地址，或一键填入下方本机测试模板。",
                            "LAN UDP discovery is not enabled; enter your server address manually or pick a local template below.",
                        ),
                        tokens.muted,
                    ));
                });

            let templates = [
                (
                    tr(lang, "本地 Emby 服务", "Local Emby (127.0.0.1)"),
                    "127.0.0.1:8096 · HTTP",
                    "http://127.0.0.1:8096",
                ),
                (
                    tr(lang, "本机回环地址", "Loopback (localhost)"),
                    "localhost:8096 · HTTP",
                    "http://localhost:8096",
                ),
            ];

            for (idx, (title, subtitle, url)) in templates.iter().enumerate() {
                Frame::new()
                    .fill(tokens.surface)
                    .stroke(Stroke::new(1.0, tokens.border))
                    .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        let row_w = ui.available_width().max(180.0);
                        let btn_w = 78.0;
                        let gap = 10.0;
                        let left_w = (row_w - btn_w - gap).max(80.0);
                        ui.set_width(row_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui_with_layout(
                                vec2(left_w, 40.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(left_w);
                                    ui.set_max_width(left_w);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.add(
                                        egui::Label::new(typography::title_md(*title, tokens.text))
                                            .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(*subtitle)
                                                .font(FontId::new(12.0, FontFamily::Monospace))
                                                .color(tokens.muted),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            ui.add_space(gap);
                            ui.allocate_ui_with_layout(
                                vec2(btn_w, 40.0),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    ui.push_id(("quick_fill_tpl", idx), |ui| {
                                        let fill_btn = ui.add(
                                            egui::Button::new(
                                                RichText::new(tr(lang, "快速填入", "Quick Fill"))
                                                    .font(FontId::new(12.0, FontFamily::Monospace))
                                                    .strong()
                                                    .color(tokens.text),
                                            )
                                            .fill(tokens.surface_high)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(16))
                                            .min_size(vec2(72.0, 28.0)),
                                        );
                                        if fill_btn
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            state.apply_quick_template(title, url);
                                        }
                                    });
                                },
                            );
                        });
                    });
            }
        });
    });
}

fn render_bound_servers_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    servers: &[BoundServerItem],
    active_server_id: Option<&str>,
    state: &mut ServerDialogState,
) {
    glass_card_frame(tokens, radii::LG).show(ui, |ui| {
        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;

            let online_count = servers.iter().filter(|s| s.authenticated).count();
            ui.horizontal(|ui| {
                ui.label(typography::headline_md(
                    tr(lang, "已绑定服务器", "Connected Servers"),
                    tokens.text,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let badge_text = if servers.is_empty() {
                        tr(lang, "暂无绑定", "None").to_string()
                    } else {
                        match lang {
                            UiLang::Zh => format!("{online_count} 个在线"),
                            UiLang::En => format!("{online_count} online"),
                        }
                    };
                    ui.label(typography::label_sm(badge_text, tokens.muted));
                });
            });

            if servers.is_empty() {
                Frame::new()
                    .fill(tokens.well)
                    .stroke(Stroke::new(1.0, tokens.border))
                    .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                    .inner_margin(Margin::symmetric(12, 16))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(typography::body_sm(
                                tr(
                                    lang,
                                    "尚未绑定任何 Emby 服务器，请在左侧填写信息连接。",
                                    "No Emby servers connected yet. Fill out the form on the left.",
                                ),
                                tokens.muted,
                            ));
                        });
                    });
                return;
            }

            for srv in servers {
                let is_active = active_server_id == Some(srv.id.as_str());
                let dot_color = if is_active {
                    tokens.primary
                } else if srv.authenticated {
                    tokens.secondary
                } else {
                    tokens.warn
                };
                let border = if is_active {
                    Stroke::new(1.0, tokens.primary.gamma_multiply(0.55))
                } else {
                    Stroke::new(1.0, tokens.border)
                };

                Frame::new()
                    .fill(tokens.surface)
                    .stroke(border)
                    .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        let row_w = ui.available_width().max(200.0);
                        let row_h = 40.0;
                        let dot_w = 10.0;
                        let dot_gap = 6.0;
                        let mid_gap = 10.0;

                        let status_label = if is_active {
                            tr(lang, "当前活跃", "Active")
                        } else {
                            tr(lang, "切换", "Switch")
                        };
                        let status_font = FontId::new(11.5, FontFamily::Monospace);
                        let status_text_w = ui
                            .painter()
                            .layout_no_wrap(status_label.to_string(), status_font.clone(), tokens.text)
                            .size()
                            .x;
                        let status_w = if is_active {
                            (status_text_w + 8.0).max(52.0)
                        } else {
                            (status_text_w + 18.0).max(48.0)
                        };
                        // 2 icon_circle_button(26.0) + 2 * 4px spacing + status control
                        let right_w = (26.0 + 4.0 + 26.0 + 6.0 + status_w).ceil();
                        let left_text_w = (row_w - dot_w - dot_gap - mid_gap - right_w).max(72.0);

                        ui.set_width(row_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;

                            let (dot_rect, _) =
                                ui.allocate_exact_size(vec2(dot_w, row_h), Sense::hover());
                            if ui.is_rect_visible(dot_rect) {
                                ui.painter().circle_filled(dot_rect.center(), 4.5, dot_color);
                            }

                            ui.add_space(dot_gap);

                            let left_resp = ui.allocate_ui_with_layout(
                                vec2(left_text_w, row_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(left_text_w);
                                    ui.set_max_width(left_text_w);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    let title_str = if srv.name.trim().is_empty() {
                                        display_host_label(&srv.url)
                                    } else {
                                        srv.name.clone()
                                    };
                                    ui.add(
                                        egui::Label::new(typography::title_md(
                                            title_str,
                                            tokens.text,
                                        ))
                                        .truncate(),
                                    );

                                    let watched_txt = format_relative_watched_compact(
                                        srv.last_watched_at,
                                        lang,
                                    );
                                    let sub_str = match srv.item_count {
                                        Some(cnt) => match lang {
                                            UiLang::Zh => format!("{cnt} 部影片 · {watched_txt}"),
                                            UiLang::En => format!("{cnt} items · {watched_txt}"),
                                        },
                                        None => {
                                            let host = display_host_label(&srv.url);
                                            if srv.server_version.trim().is_empty() {
                                                format!("{host} · {watched_txt}")
                                            } else {
                                                format!(
                                                    "{host} · Emby {} · {watched_txt}",
                                                    srv.server_version
                                                )
                                            }
                                        }
                                    };
                                    ui.add(
                                        egui::Label::new(typography::body_sm(sub_str, tokens.muted))
                                            .truncate(),
                                    );
                                },
                            );

                            ui.add_space(mid_gap);

                            let right_resp = ui.allocate_ui_with_layout(
                                vec2(right_w, row_h),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.push_id(("bound_srv_actions", srv.id.as_str()), |ui| {
                                        if icon_circle_button(
                                            ui,
                                            tokens,
                                            26.0,
                                            regular::TRASH,
                                            false,
                                            Some(tr(lang, "移除服务器", "Remove server")),
                                        )
                                        .clicked()
                                        {
                                            state.pending_bound_action =
                                                Some(BoundServerAction::Remove(srv.id.clone()));
                                        }

                                        if icon_circle_button(
                                            ui,
                                            tokens,
                                            26.0,
                                            regular::PENCIL,
                                            false,
                                            Some(tr(lang, "编辑服务器", "Edit server")),
                                        )
                                        .clicked()
                                        {
                                            state.pending_bound_action =
                                                Some(BoundServerAction::Edit(srv.id.clone()));
                                        }

                                        if is_active {
                                            ui.add_space(2.0);
                                            ui.add(
                                                egui::Label::new(typography::label_sm(
                                                    status_label,
                                                    tokens.primary,
                                                ))
                                                .selectable(false),
                                            );
                                        } else {
                                            let switch_btn = ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(status_label)
                                                            .font(status_font)
                                                            .color(tokens.muted),
                                                    )
                                                    .fill(tokens.surface_high)
                                                    .stroke(Stroke::new(1.0, tokens.border))
                                                    .corner_radius(CornerRadius::same(12))
                                                    .min_size(vec2(48.0, 24.0)),
                                                )
                                                .on_hover_cursor(CursorIcon::PointingHand);
                                            if switch_btn.clicked() {
                                                state.pending_bound_action = Some(
                                                    BoundServerAction::Select(srv.id.clone()),
                                                );
                                            }
                                        }
                                    });
                                },
                            );

                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    Id::unique(("test_bound_srv_row_rects", srv.id.as_str())),
                                    (dot_rect, left_resp.response.rect, right_resp.response.rect),
                                );
                            });
                            #[cfg(not(test))]
                            let _ = (&left_resp, &right_resp);
                        });
                    });
            }
        });
    });
}

/// Full-page CinePulse `emby_1` Add Emby Server workspace rendered inside `CentralPanel`.
pub fn render_add_server_page(
    ui: &mut Ui,
    state: &mut ServerDialogState,
    servers: &[BoundServerItem],
    active_server_id: Option<&str>,
    tokens: &ThemeTokens,
    lang: UiLang,
    topbar_collapsed: bool,
) -> ServerDialogAction {
    state.sync_fields_if_url_changed();

    let mut action = ServerDialogAction::None;
    let avail_w = ui.available_width();
    let narrow = avail_w < 680.0;
    let h_pad = if narrow { 16.0 } else { spacing::PAGE_MARGIN };
    let top_pad = if topbar_collapsed {
        if narrow { 18.0 } else { 22.0 }
    } else {
        62.0
    };
    let max_content_w = 1024.0_f32.min((avail_w - h_pad * 2.0).max(280.0));

    ScrollArea::vertical()
        .id_salt("add_server_page_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.push_id("add_server_page", |ui| {
            ui.set_width(avail_w);
            ui.add_space(top_pad);

            let left_pad = ((avail_w - max_content_w) * 0.5).max(h_pad);
            ui.horizontal(|ui| {
                ui.add_space(left_pad);
                ui.allocate_ui_with_layout(
                    vec2(max_content_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(max_content_w);

                        // Page Header
                        ui.label(typography::display_lg(
                            if state.editing_id.is_some() {
                                tr(lang, "编辑 Emby 服务器", "Edit Emby Server")
                            } else {
                                tr(lang, "添加 Emby 服务器", "Add Emby Server")
                            },
                            narrow,
                            tokens.text,
                        ));
                        ui.add_space(6.0);
                        ui.label(typography::body_md(
                            tr(
                                lang,
                                "通过快速模板或手动填写地址接入 Emby 媒体库，直接播放原盘与硬解串流。",
                                "Connect an Emby media library manually or via local templates for DirectPlay and hardware decoding.",
                            ),
                            tokens.muted,
                        ));
                        ui.add_space(spacing::SECTION);

                        // 7:5 Two-Column Grid on >= 920px, vertical stack < 920px
                        let two_col = avail_w >= 920.0;
                        if two_col {
                            let gap = spacing::GUTTER_XL;
                            let left_w = ((max_content_w - gap) * 7.0 / 12.0).floor();
                            let right_w = (max_content_w - gap - left_w).max(260.0);

                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.allocate_ui_with_layout(
                                    vec2(left_w, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(left_w);
                                        render_connection_form_card(
                                            ui,
                                            tokens,
                                            lang,
                                            state,
                                            &mut action,
                                        );
                                    },
                                );
                                ui.add_space(gap);
                                ui.allocate_ui_with_layout(
                                    vec2(right_w, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(right_w);
                                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_LG;
                                        render_lan_templates_card(ui, tokens, lang, state);
                                        render_bound_servers_card(
                                            ui,
                                            tokens,
                                            lang,
                                            servers,
                                            active_server_id,
                                            state,
                                        );
                                    },
                                );
                            });
                        } else {
                            ui.vertical(|ui| {
                                ui.set_width(max_content_w);
                                ui.spacing_mut().item_spacing.y = spacing::GUTTER_LG;
                                render_connection_form_card(
                                    ui,
                                    tokens,
                                    lang,
                                    state,
                                    &mut action,
                                );
                                render_lan_templates_card(ui, tokens, lang, state);
                                render_bound_servers_card(
                                    ui,
                                    tokens,
                                    lang,
                                    servers,
                                    active_server_id,
                                    state,
                                );
                            });
                        }

                        ui.add_space(32.0);
                    },
                );
            });
            });
        });

    action
}

pub fn render_server_dialog(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut ServerDialogState,
) -> ServerDialogAction {
    if !state.open {
        return ServerDialogAction::None;
    }

    state.sync_fields_if_url_changed();
    let mut action = ServerDialogAction::None;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close();
        return ServerDialogAction::Close;
    }

    let screen = ctx.content_rect();
    Area::new(Id::unique("server_dialog_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, 165),
            );
            if resp.clicked() {
                state.close();
                action = ServerDialogAction::Close;
            }
        });

    let modal_w = (screen.width() - 48.0).clamp(440.0, 680.0);
    let modal_max_h = (screen.height() - 64.0).max(380.0);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;

    Area::new(Id::unique("server_dialog_window"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            frosted_glass_frame(
                ui,
                tokens,
                radii::XL,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    ui.push_id("server_dialog_modal", |ui| {
                    Frame::new().inner_margin(Margin::same(24)).show(ui, |ui| {
                        ui.set_width(modal_w);
                        ui.set_max_height(modal_max_h);

                        // Header
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(regular::HARD_DRIVES)
                                    .size(18.0)
                                    .color(tokens.primary),
                            );
                            ui.label(typography::headline_md(
                                if state.editing_id.is_some() {
                                    tr(lang, "编辑 Emby 服务器配置", "Edit Emby Server")
                                } else {
                                    tr(lang, "添加 Emby 服务器", "Add Emby Server")
                                },
                                tokens.text,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_circle_button(
                                    ui,
                                    tokens,
                                    28.0,
                                    regular::X,
                                    false,
                                    Some(common::close(lang)),
                                )
                                .clicked()
                                {
                                    state.close();
                                    action = ServerDialogAction::Close;
                                }
                            });
                        });
                        ui.add_space(4.0);
                        ui.label(typography::body_sm(
                            tr(
                                lang,
                                "内置第三方服白名单伪装与纯原画直连策略，完美兼容 302 直链网盘服。",
                                "Built-in third-party client presets and strict DirectPlay for 302 CDN Emby servers.",
                            ),
                            tokens.muted,
                        ));
                        ui.add_space(14.0);

                        // Scrollable Body
                        let body_max_h = (modal_max_h - 156.0).max(200.0);
                        ScrollArea::vertical()
                            .id_salt("server_dialog_scroll")
                            .max_height(body_max_h)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 12.0;

                                // Server Name
                                ui.vertical(|ui| {
                                    ui.label(typography::label_lg(
                                        tr(lang, "服务器名称", "Server Name"),
                                        tokens.text,
                                    ));
                                    ui.add_space(4.0);
                                    cinepulse_text_input(
                                        ui,
                                        tokens,
                                        "modal_srv_name",
                                        &mut state.name,
                                        tr(lang, "如：主力影院 / 动漫服", "e.g. Main Cinema"),
                                        false,
                                        false,
                                        None,
                                    );
                                });

                                // Protocol Pills
                                ui.vertical(|ui| {
                                    render_protocol_selector(ui, tokens, lang, state);
                                });

                                // Host & Port
                                let avail_w = ui.available_width().max(260.0);
                                let gap = 12.0_f32;
                                let port_w = ((avail_w - gap) * 0.28).clamp(88.0, 140.0).floor();
                                let host_w = (avail_w - gap - port_w).max(150.0);
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.allocate_ui_with_layout(
                                        vec2(host_w, 0.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.set_width(host_w);
                                            ui.label(typography::label_lg(
                                                tr(lang, "服务器地址", "Server Address"),
                                                tokens.text,
                                            ));
                                            ui.add_space(4.0);
                                            if cinepulse_text_input(
                                                ui,
                                                tokens,
                                                "modal_srv_host",
                                                &mut state.host_input,
                                                "emby.example.com",
                                                false,
                                                false,
                                                None,
                                            ) {
                                                state.sync_url_from_fields();
                                            }
                                        },
                                    );
                                    ui.add_space(gap);
                                    ui.allocate_ui_with_layout(
                                        vec2(port_w, 0.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.set_width(port_w);
                                            ui.label(typography::label_lg(
                                                tr(lang, "端口", "Port"),
                                                tokens.text,
                                            ));
                                            ui.add_space(4.0);
                                            if cinepulse_text_input(
                                                ui,
                                                tokens,
                                                "modal_srv_port",
                                                &mut state.port_input,
                                                state.protocol.default_port(),
                                                true,
                                                false,
                                                None,
                                            ) {
                                                state.sync_url_from_fields();
                                            }
                                        },
                                    );
                                });

                                // Auth Tabs
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if pill_button(
                                        ui,
                                        tokens,
                                        Some(regular::KEY),
                                        tr(lang, "账号密码登录", "Username & Password"),
                                        state.auth_tab == ServerAuthTab::Password,
                                    )
                                    .clicked()
                                    {
                                        state.auth_tab = ServerAuthTab::Password;
                                    }
                                    if pill_button(
                                        ui,
                                        tokens,
                                        Some(regular::SHIELD_CHECK),
                                        "API Key / Token",
                                        state.auth_tab == ServerAuthTab::Token,
                                    )
                                    .clicked()
                                    {
                                        state.auth_tab = ServerAuthTab::Token;
                                    }
                                });

                                match state.auth_tab {
                                    ServerAuthTab::Password => {
                                        let pw_label = if state.editing_authenticated {
                                            tr(
                                                lang,
                                                "密码（留空保持不变）",
                                                "Password (leave blank to keep)",
                                            )
                                        } else {
                                            tr(lang, "密码", "Password")
                                        };
                                        let avail_w = ui.available_width();
                                        let gap = 12.0_f32;
                                        let col_w = ((avail_w - gap) * 0.5).floor();
                                        let right_w = (avail_w - gap - col_w).max(120.0);
                                        ui.horizontal_top(|ui| {
                                            ui.spacing_mut().item_spacing.x = 0.0;
                                            ui.allocate_ui_with_layout(
                                                vec2(col_w, 0.0),
                                                Layout::top_down(Align::Min),
                                                |ui| {
                                                    ui.set_width(col_w);
                                                    ui.label(typography::label_lg(
                                                        tr(lang, "用户名", "Username"),
                                                        tokens.text,
                                                    ));
                                                    ui.add_space(4.0);
                                                    cinepulse_text_input(
                                                        ui,
                                                        tokens,
                                                        "modal_srv_user",
                                                        &mut state.username,
                                                        tr(lang, "Emby 账号名", "Emby username"),
                                                        false,
                                                        false,
                                                        None,
                                                    );
                                                },
                                            );
                                            ui.add_space(gap);
                                            ui.allocate_ui_with_layout(
                                                vec2(right_w, 0.0),
                                                Layout::top_down(Align::Min),
                                                |ui| {
                                                    ui.set_width(right_w);
                                                    ui.label(typography::label_lg(
                                                        pw_label,
                                                        tokens.text,
                                                    ));
                                                    ui.add_space(4.0);
                                                    let mut show_pw = state.show_password;
                                                    cinepulse_text_input(
                                                        ui,
                                                        tokens,
                                                        "modal_srv_pass",
                                                        &mut state.password,
                                                        "••••••••",
                                                        false,
                                                        !show_pw,
                                                        Some(&mut show_pw),
                                                    );
                                                    state.show_password = show_pw;
                                                },
                                            );
                                        });
                                    }
                                    ServerAuthTab::Token => {
                                        ui.vertical(|ui| {
                                            ui.label(typography::label_lg(
                                                "X-Emby-Token / API Key",
                                                tokens.text,
                                            ));
                                            ui.add_space(4.0);
                                            let mut show_tok = state.show_password;
                                            cinepulse_text_input(
                                                ui,
                                                tokens,
                                                "modal_srv_token",
                                                &mut state.access_token,
                                                tr(
                                                    lang,
                                                    "填入现有 Token（留空沿用已保存凭据）",
                                                    "Paste existing token (leave blank to keep saved token)",
                                                ),
                                                true,
                                                !show_tok,
                                                Some(&mut show_tok),
                                            );
                                            state.show_password = show_tok;
                                        });
                                    }
                                }

                                // Collapsible Advanced Options
                                render_advanced_options(
                                    ui,
                                    tokens,
                                    lang,
                                    "modal",
                                    state,
                                    &mut action,
                                );

                                // Status banners
                                render_status_banners(ui, tokens, lang, state);
                            });

                        ui.add_space(12.0);
                        hairline_separator(ui, tokens);
                        ui.add_space(10.0);

                        // Footer
                        ui.horizontal(|ui| {
                            let test_lbl = if state.testing {
                                tr(lang, "探测中…", "Testing…")
                            } else {
                                tr(lang, "测试连接", "Test")
                            };
                            if ui
                                .add_enabled(
                                    !state.testing && !state.url.trim().is_empty(),
                                    egui::Button::new(
                                        RichText::new(format!(
                                            "{}  {test_lbl}",
                                            regular::WIFI_HIGH
                                        ))
                                        .size(12.5)
                                        .color(tokens.text),
                                    )
                                    .fill(tokens.surface_high)
                                    .stroke(Stroke::new(1.0, tokens.border))
                                    .corner_radius(CornerRadius::same(18))
                                    .min_size(vec2(96.0, 34.0)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                state.testing = true;
                                state.probe_msg = None;
                                state.error_msg = None;
                                action = ServerDialogAction::ProbeServer(
                                    state.build_probe_profile(&state.url),
                                );
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let save_lbl = if state.saving {
                                    tr(lang, "登录验证中…", "Signing in…")
                                } else {
                                    tr(lang, "连接并同步媒体库", "Save & Connect")
                                };
                                if ui
                                    .add_enabled_ui(
                                        !state.saving && !state.url.trim().is_empty(),
                                        |ui| {
                                            primary_pill_button(
                                                ui,
                                                tokens,
                                                Some(regular::PLUGS_CONNECTED),
                                                save_lbl,
                                            )
                                        },
                                    )
                                    .inner
                                    .clicked()
                                {
                                    state.saving = true;
                                    state.error_msg = None;
                                    action = ServerDialogAction::SaveAndConnect(
                                        state.build_save_request(),
                                    );
                                }

                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(common::cancel(lang))
                                                .size(12.5)
                                                .color(tokens.muted),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .min_size(vec2(64.0, 34.0)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    state.close();
                                    action = ServerDialogAction::Close;
                                }
                            });
                        });
                    });
                    });
                },
            );
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemeMode;
    use egui::{pos2, vec2, Context, Rect};

    #[test]
    fn protocol_and_url_sync_roundtrips_cleanly() {
        let mut st = ServerDialogState::default();
        assert_eq!(st.protocol, ServerProtocol::Https);
        assert_eq!(st.port_input, "8920");

        st.host_input = "emby.livingroom.local".to_string();
        st.sync_url_from_fields();
        assert_eq!(st.url, "https://emby.livingroom.local:8920");

        st.set_protocol(ServerProtocol::Http);
        assert_eq!(st.protocol, ServerProtocol::Http);
        assert_eq!(st.port_input, "8096");
        assert_eq!(st.url, "http://emby.livingroom.local:8096");

        st.set_protocol(ServerProtocol::Https);
        assert_eq!(st.port_input, "8920");
        assert_eq!(st.url, "https://emby.livingroom.local:8920");

        // Pasting full URL into host field auto-extracts protocol/host/port
        st.host_input = "http://127.0.0.1:8096/".to_string();
        st.sync_url_from_fields();
        assert_eq!(st.protocol, ServerProtocol::Http);
        assert_eq!(st.host_input, "127.0.0.1");
        assert_eq!(st.port_input, "8096");
        assert_eq!(st.url, "http://127.0.0.1:8096");

        // Quick template fills all fields cleanly
        st.apply_quick_template("Loopback", "http://localhost:8096");
        assert_eq!(st.name, "Loopback");
        assert_eq!(st.protocol, ServerProtocol::Http);
        assert_eq!(st.host_input, "localhost");
        assert_eq!(st.port_input, "8096");
        assert_eq!(st.url, "http://localhost:8096");
    }

    #[test]
    fn add_server_page_responsive_desktop_and_narrow_stack() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let servers = vec![
            BoundServerItem {
                id: "s1".to_string(),
                name: "Local Mock Emby".to_string(),
                url: "http://127.0.0.1:8096".to_string(),
                authenticated: true,
                item_count: Some(142),
                last_watched_at: 0,
                server_version: "4.8.10".to_string(),
            },
            BoundServerItem {
                id: "s2".to_string(),
                name: "Secondary Library".to_string(),
                url: "https://media.example.invalid:8920".to_string(),
                authenticated: false,
                item_count: None,
                last_watched_at: 0,
                server_version: String::new(),
            },
        ];

        for width in [1180.0_f32, 840.0_f32] {
            let mut st = ServerDialogState::default();
            st.apply_quick_template("Local", "http://127.0.0.1:8096");
            st.probe_msg = Some("Emby 4.8.10 · 4 ms".to_string());
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 900.0))),
                ..Default::default()
            };
            let mut page_rect = Rect::NOTHING;
            let mut out = ctx.run_ui(raw, |ui| {
                page_rect = ui
                    .allocate_ui(vec2(width, 900.0), |ui| {
                        let _ = render_add_server_page(
                            ui,
                            &mut st,
                            &servers,
                            Some("s1"),
                            &tokens,
                            UiLang::Zh,
                            false,
                        );
                        ui.min_rect()
                    })
                    .inner;
            });
            out.textures_delta.clear();
            assert!(page_rect.width() <= width + 1.0);
        }
    }

    #[test]
    fn error_and_probe_banners_redact_secrets() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut st = ServerDialogState::default();
        st.url = "http://127.0.0.1:8096".to_string();
        st.error_msg = Some("http://127.0.0.1:8096?api_key=SECRET_TOKEN_XYZ failed".to_string());

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 800.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_add_server_page(ui, &mut st, &[], None, &tokens, UiLang::Zh, false);
        });
        out.textures_delta.clear();

        fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_text(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_text(&cs.shape, &mut texts);
        }
        let joined = texts.join("\n");
        assert!(
            !joined.contains("SECRET_TOKEN_XYZ"),
            "rendered output must redact secrets: {joined}"
        );
    }

    #[test]
    fn open_edit_then_close_clears_editing_id_and_secrets() {
        let mut st = ServerDialogState::default();
        let pub_srv = PublicServerProfile {
            id: "srv-edit-1".to_string(),
            name: "Existing Library".to_string(),
            url: "https://media.example.invalid:8920".to_string(),
            backup_urls: vec!["https://backup.example.invalid:8920".to_string()],
            username: "alice".to_string(),
            user_id: "uid-1".to_string(),
            authenticated: true,
            device_id: "dev-1".to_string(),
            client_preset: "infuse".to_string(),
            client_name: "Infuse".to_string(),
            device_name: "Apple TV".to_string(),
            client_version: "8.0.0".to_string(),
            user_agent: "Infuse/8.0.0".to_string(),
            proxy_url: "http://127.0.0.1:7890".to_string(),
            allow_invalid_certs: true,
            disable_transcoding: false,
            server_version: "4.8.10".to_string(),
            last_connected_at: 100,
            last_watched_at: 200,
        };

        st.open_edit(&pub_srv);
        st.password = "mock-secret-pass".to_string();
        st.access_token = "mock-secret-tok".to_string();
        st.pending_bound_action = Some(BoundServerAction::Edit("srv-edit-1".to_string()));
        assert!(st.open);
        assert_eq!(st.editing_id.as_deref(), Some("srv-edit-1"));
        assert!(st.editing_authenticated);
        assert_eq!(st.host_input, "media.example.invalid");
        assert_eq!(st.port_input, "8920");

        st.close();
        assert!(!st.open);
        assert!(st.editing_id.is_none());
        assert!(!st.editing_authenticated);
        assert!(st.password.is_empty());
        assert!(st.access_token.is_empty());
        assert!(st.name.is_empty());
        assert!(st.url.is_empty());
        assert!(st.host_input.is_empty());
        assert!(st.pending_bound_action.is_none());
        assert_eq!(st.protocol, ServerProtocol::Https);
        assert_eq!(st.port_input, "8920");
    }

    #[test]
    fn bound_servers_rows_have_dot_gap_and_zero_overlap_at_1280_and_960() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let servers = vec![
            BoundServerItem {
                id: "srv-a".to_string(),
                name: "Anime 动漫服超长名称测试卡片标题".to_string(),
                url: "http://127.0.0.1:8836".to_string(),
                authenticated: true,
                item_count: None,
                last_watched_at: 0,
                server_version: "4.8.10.0".to_string(),
            },
            BoundServerItem {
                id: "srv-b".to_string(),
                name: "UHD 影院 4K REMUX".to_string(),
                url: "http://127.0.0.1:8837".to_string(),
                authenticated: true,
                item_count: None,
                last_watched_at: 0,
                server_version: "4.8.10.0".to_string(),
            },
        ];

        for width in [1280.0_f32, 960.0_f32] {
            let mut st = ServerDialogState::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 900.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                // Simulate CentralPanel width next to 240px desktop sidebar at 1280px, or 60px rail at 960px
                let central_w = if width >= 1024.0 { width - 240.0 } else { width - 60.0 };
                ui.allocate_ui(vec2(central_w, 900.0), |ui| {
                    let _ = render_add_server_page(
                        ui,
                        &mut st,
                        &servers,
                        Some("srv-a"),
                        &tokens,
                        UiLang::Zh,
                        false,
                    );
                });
            });
            out.textures_delta.clear();

            for srv in &servers {
                let rects: Option<(Rect, Rect, Rect)> = ctx.data_mut(|d| {
                    d.get_temp(Id::unique(("test_bound_srv_row_rects", srv.id.as_str())))
                });
                let (dot_rect, left_rect, right_rect) =
                    rects.expect("bound server row bounds must be recorded");
                assert!(
                    left_rect.min.x - dot_rect.max.x >= 5.5,
                    "status dot must have >=6px gap before server name at {width}px: dot={dot_rect:?}, left={left_rect:?}"
                );
                assert!(
                    left_rect.max.x <= right_rect.min.x + 0.1,
                    "left text column must not overlap right action buttons at {width}px: left={left_rect:?}, right={right_rect:?}"
                );
            }
        }
    }

    #[test]
    fn add_server_page_respects_topbar_collapsed_top_margin() {
        fn collect_text_rects(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((
                        ts.galley.text().to_string(),
                        Rect::from_min_size(ts.pos, ts.galley.size()),
                    ));
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_text_rects(s, out);
                    }
                }
                _ => {}
            }
        }

        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        for (width, collapsed, expected_expanded) in [
            (1280.0_f32, false, true),
            (1280.0_f32, true, false),
            (640.0_f32, false, true),
            (640.0_f32, true, false),
        ] {
            let ctx = Context::default();
            let mut st = ServerDialogState::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 900.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = render_add_server_page(
                    ui,
                    &mut st,
                    &[],
                    None,
                    &tokens,
                    UiLang::Zh,
                    collapsed,
                );
            });
            out.textures_delta.clear();

            let mut texts = Vec::new();
            for cs in &out.shapes {
                collect_text_rects(&cs.shape, &mut texts);
            }
            let (_, heading_rect) = texts
                .iter()
                .find(|(t, _)| t == "添加 Emby 服务器")
                .expect("add server heading must be rendered");
            if expected_expanded {
                assert!(
                    heading_rect.min.y >= 62.0,
                    "width={width} collapsed={collapsed}: expected min.y >= 62.0, got {heading_rect:?}"
                );
            } else {
                assert!(
                    heading_rect.min.y <= 32.0,
                    "width={width} collapsed={collapsed}: expected min.y <= 32.0, got {heading_rect:?}"
                );
            }
        }
    }

    #[test]
    fn username_and_password_inputs_have_12px_gutter_equal_height_and_flush_edges() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut st = ServerDialogState::default();

        // 1. Full-page Add Server view
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_add_server_page(
                    ui,
                    &mut st,
                    &[],
                    None,
                    &tokens,
                    UiLang::Zh,
                    false,
                );
            },
        );
        out.textures_delta.clear();

        let get_input = |salt: &str| -> Rect {
            ctx.data(|d| d.get_temp(Id::unique(("test_cp_input_rect", salt))))
                .unwrap_or(Rect::NOTHING)
        };

        let user_r = get_input("page_srv_user");
        let pass_r = get_input("page_srv_pass");
        let host_r = get_input("page_srv_host");
        let port_r = get_input("page_srv_port");
        let adv_r: Rect = ctx
            .data(|d| d.get_temp(Id::unique(("test_adv_toggle_rect", "page"))))
            .expect("advanced toggle rect recorded");

        assert!(user_r.is_positive() && pass_r.is_positive());
        let gap = pass_r.min.x - user_r.max.x;
        assert!(
            gap >= 11.5,
            "Emby 用户名 and 密码 inputs must have >= 12px horizontal gutter, got {gap:.2}px (user={user_r:?}, pass={pass_r:?})"
        );
        assert!(
            (user_r.height() - pass_r.height()).abs() <= 0.5,
            "Emby 用户名 ({:.2}px) and 密码 ({:.2}px) heights must match within 0.5px",
            user_r.height(),
            pass_r.height()
        );
        assert!(
            (37.5..=40.5).contains(&user_r.height()) && (37.5..=40.5).contains(&pass_r.height()),
            "expected uniform 38-40px input height, got user={:.2}px pass={:.2}px",
            user_r.height(),
            pass_r.height()
        );
        assert!(
            (user_r.min.x - adv_r.min.x).abs() <= 0.5
                && (host_r.min.x - adv_r.min.x).abs() <= 0.5,
            "left edges must align flush: user={} host={} adv={}",
            user_r.min.x,
            host_r.min.x,
            adv_r.min.x
        );
        assert!(
            (pass_r.max.x - adv_r.max.x).abs() <= 0.5
                && (port_r.max.x - adv_r.max.x).abs() <= 0.5,
            "right edges must align flush: pass={} port={} adv={}",
            pass_r.max.x,
            port_r.max.x,
            adv_r.max.x
        );

        // 2. Modal Server Dialog
        st.open_add();
        let mut out_modal = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_server_dialog(ui.ctx(), &tokens, UiLang::Zh, &mut st);
            },
        );
        out_modal.textures_delta.clear();

        let m_user = get_input("modal_srv_user");
        let m_pass = get_input("modal_srv_pass");
        let m_host = get_input("modal_srv_host");
        let m_port = get_input("modal_srv_port");
        let m_adv: Rect = ctx
            .data(|d| d.get_temp(Id::unique(("test_adv_toggle_rect", "modal"))))
            .expect("modal advanced toggle rect recorded");

        assert!(m_pass.min.x - m_user.max.x >= 11.5);
        assert!((m_user.height() - m_pass.height()).abs() <= 0.5);
        assert!((m_user.min.x - m_adv.min.x).abs() <= 0.5 && (m_host.min.x - m_adv.min.x).abs() <= 0.5);
        assert!((m_pass.max.x - m_adv.max.x).abs() <= 0.5 && (m_port.max.x - m_adv.max.x).abs() <= 0.5);
    }
}
