// Core design system, fonts, i18n, GPU texture pipeline, navigation & shared widgets (Worker 2A)
pub mod fonts;
pub mod glass_blur;
pub mod i18n;
pub mod poster_card;
pub mod sidebar;
pub mod texture_cache;
pub mod theme;
pub mod topbar;
pub mod widgets;

// Browsing views (Worker 2B)
pub mod detail_view;
pub mod federated_view;
pub mod home_view;
pub mod library_view;
pub mod person_view;

// Theater player & overlays (Worker 3A)
pub mod danmaku_layer;
pub mod route_switch_popover;
pub mod seek_preview_popover;
pub mod theater_player;
pub mod video_controls_popover;

// Dialogs & SettingsSheet (Worker 3B)
pub mod command_search;
pub mod local_media_dialog;
pub mod other_sources_dialog;
pub mod server_dialog;
pub mod settings_sheet;
pub mod subtitle_search_dialog;
