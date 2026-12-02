//! 票灵阁 · AstroBox 插件
//!
//! 手机侧票夹 ↔ 手环侧「票灵阁」快应用（rpk 包名 `com.nailong.wallet`）。
//! 与手环之间走 AstroBox 的 interconnect（QAIC）通道，协议 `piaolingge.pickup` v1。

use astrobox_ng_wit::exports::astrobox::psys_plugin_v4::{
    event::{self, EventType},
    lifecycle,
};

mod logger;
mod poster;
mod push;
mod qr;
mod state;
mod ticket;
mod ui;

struct Plugin;

impl event::Guest for Plugin {
    async fn on_event(event_type: EventType, event_payload: String) -> String {
        match event_type {
            // 手环 → 插件：ack / request / band_delete / band_info / poster_request / poster_ack
            EventType::InterconnectMessage => push::on_band_message(&event_payload).await,
            EventType::Timer => {
                if event_payload == "device_refresh" {
                    ui::refresh_devices().await;
                    push::register_recv_on_connected_devices().await;
                } else if event_payload == ui::POLL_PAYLOAD {
                    push::poll_sync().await;
                } else if event_payload == push::SYNC_TIMEOUT_PAYLOAD {
                    push::on_sync_timeout();
                } else if let Some(id) = event_payload.strip_prefix(poster::TICK_PREFIX) {
                    poster::on_tick(id).await;
                } else if let Some(token) = event_payload.strip_prefix(ui::ACK_TIMEOUT_PREFIX) {
                    ui::on_ack_timeout(token.parse().unwrap_or(0)).await;
                }
            }
            _ => {}
        }
        String::new()
    }

    async fn on_ui_event(event_id: String, event: event::UiEvent, event_payload: String) -> String {
        ui::handle_ui_event(&event_id, event, &event_payload).await;
        String::new()
    }

    async fn on_ui_render(element_id: String) {
        ui::render_main_ui(&element_id);
    }

    async fn on_card_render(_card_id: String) {}
}

impl lifecycle::Guest for Plugin {
    async fn on_load() {
        logger::init();
        tracing::info!("票灵阁推送器已加载（protocol={} pkg={}）", push::PROTOCOL, push::BAND_PKG);
        // 尽早为已连接设备注册 interconnect 接收，手环冷启动时的 request 才不会漏
        push::register_recv_on_connected_devices().await;
    }
}

astrobox_ng_wit::export!(Plugin);
