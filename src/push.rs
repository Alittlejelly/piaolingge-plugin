//! 手环通道：设备发现、interconnect 收发、整表推送、上行消息分发。
//!
//! 协议与手环端 `MI Band Pro/src/common/store.js` 一致（`piaolingge.pickup` v1）：
//!
//! ```jsonc
//! // 插件 → 手环
//! { "protocol": "piaolingge.pickup", "version": 1, "action": "replace", "items": [ … ] }
//! { "protocol": "piaolingge.pickup", "version": 1, "action": "clear",  "items": [] }
//! // 手环 → 插件
//! { "protocol", "type": "ack", "ok": true, "count": n }
//! { "protocol", "action": "request" }                       // 冷启动/重连时主动要整表
//! { "protocol", "action": "band_delete", "id": "12" }        // 用户在手环上左滑删了
//! { "protocol", "type": "band_info", "maxItems": 20 }        // 手环上报自己的容量上限
//! { "protocol", "type": "poster_request", "id", "w", "h" }   // 要演唱会封面
//! { "protocol", "type": "poster_ack", "id", "missing": [3] } // 缺片补传
//! { "protocol", "type": "band_debug", "build", "ver", "ev", "d" }
//! ```

use astrobox_ng_wit::astrobox::psys_host_v4;
use serde_json::{json, Value};

use crate::state;
use crate::ticket::Ticket;

/// 手环端快应用的包名（rpk manifest.json 的 package 字段）
pub const BAND_PKG: &str = "com.nailong.wallet";
pub const PROTOCOL: &str = "piaolingge.pickup";
pub const VERSION: u64 = 1;

pub async fn connected_devices() -> Vec<psys_host_v4::device::DeviceInfo> {
    psys_host_v4::device::get_connected_device_list().await
}

/// 为所有已连接设备注册 interconnect 接收。
/// 不注册的话手环发来的 request / band_delete / poster_request 一律到不了插件。
pub async fn register_recv_on_connected_devices() {
    for d in connected_devices().await {
        let already = {
            let mut st = state::lock();
            if st.registered_devices.iter().any(|a| a == &d.addr) {
                true
            } else {
                st.registered_devices.push(d.addr.clone());
                false
            }
        };
        if already {
            continue;
        }
        match psys_host_v4::register::register_interconnect_recv(d.addr.clone(), BAND_PKG.to_string())
            .await
        {
            Ok(()) => tracing::info!("已注册手环消息接收：{} ({})", d.name, d.addr),
            Err(e) => {
                tracing::warn!("注册手环消息接收失败：{} ({}): {}", d.name, d.addr, e);
                state::lock().registered_devices.retain(|a| a != &d.addr);
            }
        }
    }
}

/// 清空**目标设备**的票夹（显式的 action=clear）。
/// 返回 (是否已发出, 文案)：只有真发出去了，调用方才应该把插件票夹也清掉。
pub async fn clear_selected() -> (bool, String) {
    let target = {
        let st = state::lock();
        st.selected_addr.clone().and_then(|addr| {
            st.devices
                .iter()
                .find(|(a, _)| *a == addr)
                .map(|(a, n)| (a.clone(), n.clone()))
        })
    };
    let Some((addr, name)) = target else {
        return (false, "没有选中目标设备".into());
    };
    let payload = json!({
        "protocol": PROTOCOL,
        "version": VERSION,
        "action": "clear",
        "items": [],
    });
    match send_json(&addr, &payload).await {
        Ok(()) => (true, format!("已清空「{name}」的票夹")),
        Err(e) => (false, format!("清空「{name}」失败：{e}")),
    }
}

/// 往指定地址发一包（JSON 字符串）
pub async fn send_json(addr: &str, value: &Value) -> Result<(), String> {
    psys_host_v4::interconnect::send_qaic_message(
        addr.to_string(),
        BAND_PKG.to_string(),
        value.to_string(),
    )
    .await
}

/// 用票夹当前内容组装整表 payload；`cap` 是手环上报的容量上限。
///
/// 返回 `None` 表示「没东西可推」——**这种情况绝不发 clear**：
/// 插件重启后票夹是空的，若把空表当 clear 推过去，手环上原有的票会被清掉。
/// 要清空手环只能点「清空手环票夹」（显式的 action=clear）。
///
/// 关键点：只要 action=replace 就带上 `revive: [全部 id]`。
/// 手环端会给「用户在环上删过的票」记墓碑（保留 14 天），replace 时按 id 过滤；
/// 只有 revive 里的 id 会先删墓碑再落表。本插件的票夹就是唯一事实来源，
/// 所以凡是我们发出去的票都要求手环显示——否则 id 一撞上旧墓碑，票会「闪一下就没了」。
pub fn build_payload(tickets: &[&Ticket], cap: usize) -> Option<(Value, usize)> {
    let items: Vec<Value> = tickets.iter().take(cap).map(|t| t.to_band_item()).collect();
    let count = items.len();
    if count == 0 {
        return None;
    }
    let revive: Vec<String> = tickets.iter().take(cap).map(|t| t.id.clone()).collect();
    let mut payload = json!({
        "protocol": PROTOCOL,
        "version": VERSION,
        "action": "replace",
        "items": items,
    });
    if let Value::Object(map) = &mut payload {
        map.insert("revive".into(), json!(revive));
    }
    Some((payload, count))
}

/// 整表推送的结果文案（同时写进 push_status / band_status）
pub struct PushOutcome {
    pub count: usize,
    pub targets: usize,
    pub ok: usize,
    /// 因为超过手环容量被截掉的张数（在 push_selected 里算好，避免 message() 再去拿锁）
    pub skipped: usize,
    pub lines: Vec<String>,
}

impl PushOutcome {
    pub fn message(&self) -> String {
        if self.targets == 0 {
            return "未找到已连接的手环，请先在 AstroBox 里连接设备".into();
        }
        let note = if self.skipped > 0 {
            format!("（手环容量不够，有 {} 张没发）", self.skipped)
        } else {
            String::new()
        };
        if self.ok == self.targets {
            format!("已把 {} 张票推送到 {} 台设备 ✓{}", self.count, self.ok, note)
        } else {
            format!(
                "推送完成 {}/{}：{}{}",
                self.ok,
                self.targets,
                self.lines.join("；"),
                note
            )
        }
    }
}

/// 把当前票夹推给**目标设备**（页面「手环」卡里选中的那台）。
///
/// 只推给目标设备：多设备同时连着时，若把 A 的票夹推给 B，两边的票就串了。
/// 插件票夹始终等于「目标设备的票夹」，换设备请先在卡片里切换。
pub async fn push_selected() -> PushOutcome {
    let (payload, count, skipped, target) = {
        let st = state::lock();
        let pushable = st.pushable();
        let cap = st.cap();
        let target = st.selected_addr.clone().and_then(|addr| {
            st.devices
                .iter()
                .find(|(a, _)| *a == addr)
                .map(|(a, n)| (a.clone(), n.clone()))
        });
        match build_payload(&pushable, cap) {
            Some((p, c)) => (Some(p), c, pushable.len().saturating_sub(c), target),
            None => (None, 0, 0, target),
        }
    };

    let Some((addr, name)) = target else {
        return PushOutcome {
            count,
            targets: 0,
            ok: 0,
            skipped,
            lines: Vec::new(),
        };
    };
    let Some(payload) = payload else {
        return PushOutcome {
            count: 0,
            targets: 0,
            ok: 0,
            skipped: 0,
            lines: Vec::new(),
        };
    };

    match send_json(&addr, &payload).await {
        Ok(()) => PushOutcome {
            count,
            targets: 1,
            ok: 1,
            skipped,
            lines: vec![format!("「{name}」成功")],
        },
        Err(e) => PushOutcome {
            count,
            targets: 1,
            ok: 0,
            skipped,
            lines: vec![format!("「{name}」失败：{e}")],
        },
    }
}

/// 把当前票夹推给一台设备（手环主动 request 时用这个，避免打扰别的设备）。
/// 票夹空时返回 Err —— 绝不拿空表去 clear 手环。
pub async fn push_to_device(addr: &str) -> Result<usize, String> {
    let payload = {
        let st = state::lock();
        let pushable = st.pushable();
        build_payload(&pushable, st.cap())
    };
    let Some((payload, count)) = payload else {
        return Err("插件票夹是空的，没有可推的内容".into());
    };
    send_json(addr, &payload).await.map(|_| count)
}

/// 让手环把它本地的票夹回传（手环端 store.js 的 action=export 分支）
pub async fn request_export(addr: &str) -> Result<(), String> {
    let req = json!({
        "protocol": PROTOCOL,
        "version": VERSION,
        "action": "export",
        "reason": "astrobox-plugin",
        "sentAt": state::now_ms(),
    });
    send_json(addr, &req).await
}

/// 清空票夹：只清**目标设备**（多设备时不清别的设备）
pub async fn clear_band() -> (bool, String) {
    clear_selected().await
}

// ────────────────────────── 上行消息 ──────────────────────────

/// 手环消息可能带的信封字段（由外往内依次尝试）
const MSG_WRAP_KEYS: [&str; 7] = ["data", "payload", "message", "msg", "body", "content", "text"];
/// 宿主把 interconnect 的二进制载荷 hex 编码后放在这些字段里
const MSG_HEX_KEYS: [&str; 3] = ["payloadHex", "payload_hex", "payloadhex"];

fn decode_hex_payload(s: &str) -> Option<Value> {
    let mut bytes = Vec::with_capacity(s.len() / 2);
    let mut hi: Option<u8> = None;
    for c in s.bytes() {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        match hi {
            None => hi = Some(d),
            Some(h) => {
                bytes.push((h << 4) | d);
                hi = None;
            }
        }
    }
    if hi.is_some() || bytes.is_empty() {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    serde_json::from_str::<Value>(text.trim()).ok()
}

/// 手环端发消息是 `connect.send({ data: body })`，桥接层会把 send 的参数整体序列化，
/// 于是插件端拿到的字符串是 `{"data":{…}}` 或 `{"data":"{…}"}`；实机上还见过
/// `{"addr":"…","payloadHex":"7b227072…"}`。三条路一起走，直到看见 protocol / type / action。
fn unwrap_message(mut v: Value) -> Value {
    for _ in 0..4 {
        if v.get("protocol").is_some() || v.get("type").is_some() || v.get("action").is_some() {
            return v;
        }
        let inner = match &v {
            Value::String(s) => serde_json::from_str::<Value>(s).ok(),
            Value::Object(map) => {
                let from_wrap = MSG_WRAP_KEYS
                    .iter()
                    .find_map(|k| map.get(*k))
                    .and_then(|inner| match inner {
                        Value::String(s) => serde_json::from_str::<Value>(s).ok(),
                        Value::Object(_) | Value::Array(_) => Some(inner.clone()),
                        _ => None,
                    });
                from_wrap.or_else(|| {
                    MSG_HEX_KEYS
                        .iter()
                        .find_map(|k| map.get(*k).and_then(Value::as_str))
                        .and_then(decode_hex_payload)
                })
            }
            _ => None,
        };
        match inner {
            Some(next) => v = next,
            None => return v,
        }
    }
    v
}

/// 宿主事件里带的来源地址：`{"addr":"20:25:CC:78:53:93","payloadHex":…}`
fn pick_addr(raw: &Value) -> Option<String> {
    ["addr", "address", "deviceAddr", "device_addr"]
        .iter()
        .find_map(|k| raw.get(*k).and_then(Value::as_str))
        .map(|s| s.to_string())
}

fn preview(s: &str) -> String {
    const MAX: usize = 200;
    if s.chars().count() <= MAX {
        return s.to_string();
    }
    let head: String = s.chars().take(MAX).collect();
    format!("{head}…（共 {} 字节）", s.len())
}

/// 把「票灵阁」快应用拉到前台。
///
/// 手环端 `@system.interconnect` 的通道只在这个 rpk 运行时才通：插件推过去的数据
/// 如果它没在前台，可能根本没人接。推开之后它会发 `action=request`，插件回推整表，
/// 于是"点推送 → 表上马上看到"。
pub async fn launch_band_app(addr: &str) -> Result<(), String> {
    let apps = psys_host_v4::thirdpartyapp::get_thirdparty_app_list(addr.to_string())
        .await
        .map_err(|e| format!("取手环应用列表失败：{e}"))?;
    let found = apps
        .into_iter()
        .find(|a| a.package_name == BAND_PKG)
        .ok_or_else(|| format!("手环上没装「票灵阁」（{BAND_PKG}）"))?;
    psys_host_v4::thirdpartyapp::launch_qa(
        addr.to_string(),
        found,
        "pages/index".to_string(),
    )
    .await
    .map_err(|e| format!("拉起「票灵阁」失败：{e}"))
}

/// 手环消息入口
pub async fn on_band_message(payload: &str) {
    let Ok(raw) = serde_json::from_str::<Value>(payload) else {
        tracing::info!("收到无法解析的手环消息：{}", preview(payload));
        return;
    };
    let addr = pick_addr(&raw);
    let v = unwrap_message(raw);

    let protocol_ok = v
        .get("protocol")
        .and_then(Value::as_str)
        .map(|p| p == PROTOCOL)
        .unwrap_or(false);
    if !protocol_ok {
        tracing::info!("忽略手环消息（非票灵阁协议）：{}", preview(payload));
        return;
    }

    let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
    let action = v.get("action").and_then(Value::as_str).unwrap_or("");

    match (ty, action) {
        ("ack", _) => on_ack(&v),
        ("band_info", _) => on_band_info(&v),
        ("poster_request", _) => {
            let id = v.get("id").and_then(Value::as_str).unwrap_or("");
            let w = v.get("w").and_then(Value::as_u64).unwrap_or(0) as u32;
            let h = v.get("h").and_then(Value::as_u64).unwrap_or(0) as u32;
            crate::poster::on_request(addr, id, w, h).await;
        }
        ("poster_ack", _) => {
            let id = v.get("id").and_then(Value::as_str).unwrap_or("");
            let missing: Vec<usize> = v
                .get("missing")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_u64().map(|n| n as usize))
                        .collect()
                })
                .unwrap_or_default();
            crate::poster::on_ack(addr, id, missing);
        }
        (_, "request") => on_request_push(addr).await,
        (_, "export") => on_export(addr, &v),
        (_, "band_delete") => on_band_delete(&v),
        (_, "navi_request") => {
            // 本插件不做高德导航帧转发：手环进导航页时不回包即可
            tracing::info!("手环请求导航帧（本插件未启用导航转发），忽略");
        }
        ("amap_island", _) => {
            tracing::info!("忽略手环导航回显");
        }
        ("band_debug", _) => {
            tracing::info!("手环调试事件：{}", preview(&v.to_string()));
        }
        _ => {
            tracing::info!(
                "忽略手环消息（type={ty:?} action={action:?}）：{}",
                preview(&v.to_string())
            );
        }
    }
    crate::ui::rerender_for_band();
}

/// 手环回执：`{ type:"ack", ok, count }`。
/// count 是手环**过滤后真正落表的条数**，比我们自己发了多少更有诊断价值。
fn on_ack(v: &Value) {
    let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(true);
    let count = v.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    tracing::info!("手环回执：ok={ok} 落表 {count} 张");
    let mut st = state::lock();
    st.last_ack = Some(count);
    // 回执来了：取消「没回执」的超时提示
    st.ack_waiting = false;
    if let Some(t) = st.ack_timer.take() {
        psys_host_v4::timer::clear_timer(t);
    }
    st.band_status = if ok {
        format!("手环已接收 {count} 张票 ✓")
    } else {
        "手环回执：接收失败".into()
    };
}

/// 手环上报容量：`{ type:"band_info", maxItems }`
fn on_band_info(v: &Value) {
    let max = v.get("maxItems").and_then(Value::as_u64).unwrap_or(0) as usize;
    if max == 0 {
        return;
    }
    let cap = max.clamp(1, state::BAND_MAX_ITEMS_CAP);
    let mut st = state::lock();
    st.band_max_items = cap;
    st.band_status = format!("手环可存 {cap} 张票");
}

/// 手环冷启动 / 重连时主动要整表。
///
/// **只服务目标设备**：多设备同时连着时，把目标设备的票夹推给别的设备会让两边数据串掉，
/// 所以非目标设备的请求直接忽略（它自己那份票不动）。
/// 插件票夹是空的时候（AstroBox 刚重启）也不回空表，改成反过来读手环。
async fn on_request_push(addr: Option<String>) {
    let selected = state::lock().selected_addr.clone();

    if let (Some(a), Some(s)) = (addr.as_ref(), selected.as_ref()) {
        if a != s {
            tracing::info!("忽略非目标设备 {a} 的数据请求（当前目标设备是 {s}）");
            return;
        }
    }
    let target = addr.clone().or_else(|| selected.clone());
    let Some(target) = target else {
        tracing::info!("手环请求票夹，但没有可用的目标设备，忽略");
        return;
    };

    let empty = state::lock().pushable().is_empty();
    if empty {
        let msg = match request_export(&target).await {
            Ok(()) => "手环来要数据，但插件票夹是空的 → 改成从手环读票夹".to_string(),
            Err(e) => format!("手环来要数据，插件票夹是空的；回读失败：{e}"),
        };
        tracing::info!("{msg}");
        state::lock().push_status = msg;
        return;
    }

    let msg = match push_to_device(&target).await {
        Ok(n) => format!("手环请求票夹 → 已回推 {n} 张"),
        Err(e) => format!("手环请求票夹 → 回推失败：{e}"),
    };
    tracing::info!("{msg}");
    state::lock().push_status = msg;
}

/// 手环回传的整表：`{ action:"export", ok:true, items:[…] }`
///
/// 只认**目标设备**的回传：多设备同时连着时，别的设备的票夹不能覆盖插件票夹，
/// 否则再推回去就把两台的票串在一起了。
fn on_export(addr: Option<String>, v: &Value) {
    if let (Some(a), Some(sel)) = (addr.as_ref(), state::lock().selected_addr.as_ref()) {
        if a != sel {
            tracing::info!("忽略非目标设备 {a} 的票夹回传（当前目标设备 {sel}）");
            return;
        }
    }
    // 兼容 items 直接放顶层，或包在 payload 里
    let rows = v
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| {
            v.get("payload")
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
        })
        .cloned()
        .unwrap_or_default();

    let mut imported: Vec<Ticket> = Vec::new();
    let mut failed = 0usize;
    for row in &rows {
        match Ticket::from_json(row) {
            Ok(t) => imported.push(t),
            Err(_) => failed += 1,
        }
    }
    let count = imported.len();

    // 封面是本机文件：同 id 的票把已有封面带过来，别因为一次同步就把图丢了
    {
        let st = state::lock();
        for t in imported.iter_mut() {
            if let Some(old) = st.tickets.iter().find(|o| o.id == t.id) {
                if t.poster.is_none() && old.poster.is_some() {
                    t.poster = old.poster.clone();
                    t.poster_name = old.poster_name.clone();
                }
            }
        }
    }

    // 手环上没有、但本地有、也不是在手环上删掉的票 = 还没推上去的新票。
    // 这种票必须留着，否则「加完票关掉页面再打开」就会被一次同步清空。
    let mut kept = 0usize;
    {
        let st = state::lock();
        let band_ids: Vec<String> = imported.iter().map(|t| t.id.clone()).collect();
        for t in st.tickets.iter() {
            let on_band = band_ids.iter().any(|id| id == &t.id);
            if !on_band && !st.band_deleted.contains(&t.id) {
                imported.push(t.clone());
                kept += 1;
            }
        }
    }

    {
        let mut st = state::lock();
        st.sync_waiting = false;
        if let Some(t) = st.sync_timer.take() {
            psys_host_v4::timer::clear_timer(t);
        }
        st.last_sync_ms = state::now_ms();
        st.tickets = imported;
        st.open_ticket = None;
        st.band_status = if count == 0 {
            "手环票夹是空的（已同步）".to_string()
        } else {
            format!("已从手环同步 {count} 张票 ✓")
        };
        if kept > 0 {
            st.band_status
                .push_str(&format!("；另有 {kept} 张本地新票还没推送"));
        }
        if failed > 0 {
            st.band_status
                .push_str(&format!("；{failed} 条格式不全已跳过"));
        }
    }
    tracing::info!("从手环同步票夹：{count} 张（本地未推送 {kept} 张，跳过 {failed} 条）");
}

/// 自动同步：定时向手环要一次票夹。
/// 手机 App 推给手环的票，会经过这里被插件收进来（环上的票夹就是两边共同的真相）。
pub async fn poll_sync() {
    let (enabled, waiting, addr) = {
        let st = state::lock();
        (
            st.poll_enabled,
            st.sync_waiting,
            st.selected_addr
                .clone()
                .or_else(|| st.devices.first().map(|(a, _)| a.clone())),
        )
    };
    if !enabled || waiting {
        return;
    }
    let Some(addr) = addr else { return };
    if request_export(&addr).await.is_ok() {
        // 手环上的应用没在前台时不会回包：5 秒后放开闸门，下一轮再试
        let mut st = state::lock();
        st.sync_waiting = true;
        let timer = psys_host_v4::timer::set_timeout(SYNC_TIMEOUT_MS, SYNC_TIMEOUT_PAYLOAD);
        st.sync_timer = Some(timer);
        tracing::info!("自动同步：已向手环请求票夹");
    }
}

pub const SYNC_TIMEOUT_MS: u64 = 5000;
pub const SYNC_TIMEOUT_PAYLOAD: &str = "piaolingge_sync_timeout";

/// 导出请求超时：手环没开「票灵阁」时不会有回包，静默放开就好
pub fn on_sync_timeout() {
    let mut st = state::lock();
    st.sync_waiting = false;
    st.sync_timer = None;
}

/// 手环上左滑删除：`{ action:"band_delete", id }`
fn on_band_delete(v: &Value) {
    let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    if id.is_empty() {
        return;
    }
    let mut st = state::lock();
    st.mark_band_deleted(&id);
    let removed = st.ticket_index(&id).map(|i| st.tickets.remove(i));
    st.band_status = match removed {
        Some(t) => format!("手环上删掉了「{}」，已同步移除", t.display_name()),
        None => "手环上删掉了一张票（本地已无该票）".into(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parsed(raw: &str) -> Value {
        unwrap_message(serde_json::from_str::<Value>(raw).expect("raw json"))
    }

    #[test]
    fn plain_packet_untouched() {
        let v = parsed(&json!({"protocol": PROTOCOL, "type": "ack", "count": 2}).to_string());
        assert_eq!(v.get("type").and_then(Value::as_str), Some("ack"));
    }

    #[test]
    fn data_envelope_unwrapped() {
        let v = parsed(
            &json!({"data": {"protocol": PROTOCOL, "action": "request"}}).to_string(),
        );
        assert_eq!(v.get("action").and_then(Value::as_str), Some("request"));
    }

    #[test]
    fn hex_envelope_unwrapped() {
        let body = json!({"protocol": PROTOCOL, "type": "band_info", "maxItems": 20}).to_string();
        let hex: String = body.bytes().map(|b| format!("{b:02x}")).collect();
        let v = parsed(&json!({"addr": "20:25:CC:78:53:93", "payloadHex": hex}).to_string());
        assert_eq!(v.get("maxItems").and_then(Value::as_u64), Some(20));
    }

    #[test]
    fn addr_is_kept() {
        let raw: Value = serde_json::from_str(&json!({
            "addr": "AA:BB", "data": {"protocol": PROTOCOL, "action": "request"}
        })
        .to_string())
        .unwrap();
        assert_eq!(pick_addr(&raw).as_deref(), Some("AA:BB"));
    }

    /// 空票夹不产生 payload：绝不能拿空表当 clear 把手环清掉
    #[test]
    fn empty_tickets_produce_no_payload() {
        assert!(build_payload(&[], 20).is_none());
    }

    /// replace 必须带 revive：手环按 id 记删除墓碑，只有 revive 里的 id 才会被放行
    #[test]
    fn replace_carries_revive() {
        let tickets: Vec<Ticket> = (0..2)
            .map(|i| Ticket {
                id: format!("id{i}"),
                code: format!("C{i}"),
                ..Default::default()
            })
            .collect();
        let refs: Vec<&Ticket> = tickets.iter().collect();
        let (payload, count) = build_payload(&refs, 20).expect("payload");
        assert_eq!(count, 2);
        assert_eq!(payload["action"], "replace");
        let revive = payload["revive"].as_array().expect("revive");
        assert_eq!(revive.len(), 2);
        assert_eq!(revive[0], "id0");
    }

    #[test]
    fn truncates_to_cap() {
        let tickets: Vec<Ticket> = (0..5)
            .map(|i| Ticket {
                id: i.to_string(),
                code: format!("C{i}"),
                ..Default::default()
            })
            .collect();
        let refs: Vec<&Ticket> = tickets.iter().collect();
        let (payload, count) = build_payload(&refs, 3).expect("payload");
        assert_eq!(count, 3);
        assert_eq!(payload["items"].as_array().unwrap().len(), 3);
        assert_eq!(payload["revive"].as_array().unwrap().len(), 3);
    }

    /// 手环回传的整表能解析回票券（票夹 ← 手环）
    #[test]
    fn imports_band_export_rows() {
        let payload = json!({
            "protocol": PROTOCOL,
            "action": "export",
            "ok": true,
            "items": [
                {"id": "a1", "brand": "瑞幸", "name": "瑞幸", "type": "meal", "code": "A128", "used": false},
                {"id": "a2", "brand": "顺丰", "type": "package", "code": "882314567890", "qr": "", "hasQr": false}
            ]
        });
        let rows = payload["items"].as_array().expect("items");
        let parsed: Vec<Ticket> = rows
            .iter()
            .filter_map(|r| Ticket::from_json(r).ok())
            .collect();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].code, "A128");
        assert_eq!(parsed[1].ty, crate::ticket::TicketType::Package);
    }
}
