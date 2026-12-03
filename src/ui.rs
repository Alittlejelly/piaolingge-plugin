//! 插件页面 UI（psys-world-v4 的 ui Builder API）。
//!
//! 版式沿用 AstroBox 插件模板那套「圆角行卡片 + 自绘行选择」：
//! 设备、票夹、录入、文件、推送各一张卡，操作结果统一落到最下面的状态卡。

use astrobox_ng_wit::astrobox::psys_host_v4::{self, ui};
use serde_json::Value;

use crate::state::{self, AppState};
use crate::ticket::{Ticket, TicketType};

pub const EVENT_REFRESH_DEVICES: &str = "pg_refresh_devices";
pub const EVENT_DEVICE_PICK_PREFIX: &str = "pg_device_pick_";
pub const EVENT_TICKET_PREFIX: &str = "pg_ticket_";
pub const EVENT_FORM_TOGGLE: &str = "pg_form_toggle";
/// 表单字段的输入事件统一用 `pg_form_field_<key>`
pub const EVENT_FORM_FIELD_PREFIX: &str = "pg_form_field_";
pub const EVENT_FORM_TYPE_PREFIX: &str = "pg_form_type_";
pub const EVENT_FORM_ADD: &str = "pg_form_add";
pub const EVENT_FORM_CLEAR: &str = "pg_form_clear";
/// 取消编辑（不改票，回到录入状态）
pub const EVENT_FORM_CANCEL: &str = "pg_form_cancel";
/// 录入卡：从图片识别 / 清除二维码（不再让人手打二维码内容）
pub const EVENT_FORM_QR_IMAGE: &str = "pg_form_qr_image";
pub const EVENT_FORM_QR_RESET: &str = "pg_form_qr_reset";
/// 录入卡：演唱会封面导入 / 清除
pub const EVENT_FORM_POSTER_IMAGE: &str = "pg_form_poster_image";
pub const EVENT_FORM_POSTER_RESET: &str = "pg_form_poster_reset";
pub const EVENT_ADD_CLIPBOARD: &str = "pg_add_clipboard";
pub const EVENT_PUSH: &str = "pg_push";
pub const EVENT_CLEAR_BAND: &str = "pg_clear_band";
/// 把手环里现有的票读回插件票夹（rpk 的 action=export）
pub const EVENT_READ_BAND: &str = "pg_read_band";
/// 演唱会票的票号/名称等编辑入口：`pg_tk_edit_<下标>`
pub const EVENT_TK_EDIT_PREFIX: &str = "pg_tk_edit_";
/// 票券行展开后的操作按钮：`pg_tk_<动作>_<下标>`
pub const EVENT_TK_USED_PREFIX: &str = "pg_tk_used_";
pub const EVENT_TK_POSTER_PREFIX: &str = "pg_tk_poster_";
pub const EVENT_TK_DEL_PREFIX: &str = "pg_tk_del_";
pub const EVENT_TK_CLOSE_PREFIX: &str = "pg_tk_close_";
/// 二维码：点按钮导入图片（不再有输入框）
pub const EVENT_TK_QR_IMG_PREFIX: &str = "pg_tk_qr_img_";
pub const EVENT_TK_QR_CLR_PREFIX: &str = "pg_tk_qr_clr_";

const BG: &str = "#191919";
const CARD: &str = "#262626";
const CARD_HI: &str = "#333333";
const BLUE: &str = "#0090FF";
const RED: &str = "#C14848";
const WHITE: &str = "#FFFFFF";
const MUTED: &str = "#9A9A9A";

// ────────────────────────── 事件入口 ──────────────────────────

pub async fn handle_ui_event(event_id: &str, event: ui::Event, payload: &str) {
    // 输入框的文字靠 INPUT 事件回传（宿主不会替我们保存）。
    // 这里绝对不能重渲染：一渲染输入框就重建，焦点和光标都会丢。
    if matches!(event, ui::Event::Input | ui::Event::Change) {
        let value = parse_input_value(payload);
        let mut st = state::lock();
        if let Some(key) = event_id.strip_prefix(EVENT_FORM_FIELD_PREFIX) {
            st.form_set(key, value);
        }
        return;
    }
    if !matches!(event, ui::Event::Click) {
        return;
    }
    if let Some(idx) = event_id.strip_prefix(EVENT_DEVICE_PICK_PREFIX) {
        if let Ok(i) = idx.parse::<usize>() {
            pick_device(i).await;
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TICKET_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            // 再点一次同一行就收起来
            let mut st = state::lock();
            let open = st.open_ticket != Some(i);
            st.open_ticket = if open { Some(i) } else { None };
            drop(st);
            rerender();
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_FORM_TYPE_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            if let Some(t) = TicketType::all().get(i).copied() {
                let mut st = state::lock();
                st.form_type = t;
                drop(st);
                rerender();
            }
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_QR_IMG_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            qr_from_image_for(i).await;
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_QR_CLR_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            clear_ticket_qr(i).await;
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_EDIT_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            begin_edit(i);
            rerender();
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_USED_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            toggle_used(i);
            rerender();
            // 本地改了就往手环推一次，免得下一轮自动同步又把它按环上的旧状态盖回来
            push_quietly().await;
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_POSTER_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            attach_poster(i).await;
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_DEL_PREFIX) {
        if let Ok(i) = rest.parse::<usize>() {
            remove_ticket(i);
            rerender();
            // 本地删了也要让手环删（否则下一轮自动同步会把它同步回来）
            push_quietly().await;
        }
        return;
    }
    if let Some(rest) = event_id.strip_prefix(EVENT_TK_CLOSE_PREFIX) {
        if rest.parse::<usize>().is_ok() {
            state::lock().open_ticket = None;
            rerender();
        }
        return;
    }
    match event_id {
        EVENT_REFRESH_DEVICES => {
            state::lock().push_status.clear();
            refresh_devices().await;
            crate::push::register_recv_on_connected_devices().await;
        }
        EVENT_FORM_TOGGLE => {
            let mut st = state::lock();
            st.form_open = !st.form_open;
            if !st.form_open {
                st.form_clear();
                st.form_poster = None;
                st.form_poster_name.clear();
                st.form_type = TicketType::Meal;
                st.edit_index = None;
            }
            st.form_key += 1;
            st.open_ticket = None;
            drop(st);
            rerender();
        }
        EVENT_FORM_ADD => submit_form().await,
        EVENT_FORM_QR_IMAGE => form_qr_from_image().await,
        EVENT_FORM_QR_RESET => {
            state::lock().form_set("qr", String::new());
            set_status("已清除待添加的二维码");
            rerender();
        }
        EVENT_FORM_POSTER_IMAGE => form_poster_from_image().await,
        EVENT_FORM_POSTER_RESET => {
            {
                let mut st = state::lock();
                st.form_poster = None;
                st.form_poster_name.clear();
            }
            set_status("已清除待添加的封面");
            rerender();
        }
        EVENT_FORM_CLEAR => {
            let mut st = state::lock();
            st.form_clear();
            st.form_type = TicketType::Meal;
            st.form_key += 1;
            drop(st);
            rerender();
        }
        EVENT_FORM_CANCEL => {
            cancel_edit();
            rerender();
        }
        EVENT_ADD_CLIPBOARD => add_from_clipboard().await,
        EVENT_PUSH => push_flow().await,
        EVENT_TOGGLE_POLL => {
            let mut st = state::lock();
            st.poll_enabled = !st.poll_enabled;
            st.status = if st.poll_enabled {
                "自动同步已开启：每 60 秒向手环要一次票夹".into()
            } else {
                "自动同步已关闭".into()
            };
            drop(st);
            rerender();
        }
        EVENT_READ_BAND => read_band_flow().await,
        EVENT_CLEAR_BAND => clear_band_flow().await,
        _ => {}
    }
}

/// INPUT/CHANGE 事件的载荷是前端 `JSON.stringify({type:"input", value})`；
/// 万一哪天变成裸字符串，也照样能收。
fn parse_input_value(payload: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(payload) {
        if let Some(s) = v.get("value").and_then(Value::as_str) {
            return s.to_string();
        }
    }
    payload.to_string()
}

/// 切换目标设备。换设备后立刻向新设备要一次票夹——
/// 插件票夹始终对应「目标设备」，不拉就会把上一台设备的票显示成这一台的。
async fn pick_device(i: usize) {
    let chosen = { state::lock().devices.get(i).cloned() };
    if let Some((addr, name)) = chosen {
        state::lock().status = format!("已切到「{name}」，正在同步它的票夹…");
        adopt_device(addr, name).await;
    }
}

/// 把某个设备认定为当前目标设备，并且**立刻**让它重新发一次票夹。
/// 首次打开页面、手动切设备、手环重连换了地址都走这里：插件票夹 == 当前目标设备的票夹，
/// 换了设备不重新拉，就会拿上一台的票去推这一台，两边数据串掉。
async fn adopt_device(addr: String, name: String) {
    {
        let mut st = state::lock();
        if st.selected_addr.as_deref() != Some(addr.as_str()) {
            // 换设备等于换了一份票夹：旧数据先清掉，免得两边串
            st.tickets.clear();
            st.band_deleted.clear();
            st.poster_cache.clear();
        }
        st.selected_addr = Some(addr.clone());
        st.sync_waiting = false;
    }
    // 表单可能开着（用户在打字），用 for_band 版本避免重画丢字
    rerender_for_band();
    request_sync_now(&addr, &name).await;
}

/// 立刻向指定设备要一次票夹（首次打开页面、切换设备时用）
async fn request_sync_now(addr: &str, name: &str) {
    {
        let mut st = state::lock();
        if let Some(t) = st.sync_timer.take() {
            psys_host_v4::timer::clear_timer(t);
        }
        st.sync_waiting = true;
    }
    match crate::push::request_export(addr).await {
        Ok(()) => {
            let mut st = state::lock();
            let timer = psys_host_v4::timer::set_timeout(
                crate::push::SYNC_TIMEOUT_MS,
                crate::push::SYNC_TIMEOUT_PAYLOAD,
            );
            st.sync_timer = Some(timer);
            st.status = format!("已向「{name}」请求票夹（手环上要打开着「票灵阁」）");
        }
        Err(e) => {
            {
                let mut st = state::lock();
                st.sync_waiting = false;
                st.status = format!("向「{name}」请求票夹失败：{e}");
            }
            rerender();
        }
    }
}

fn set_status(s: impl Into<String>) {
    state::lock().status = s.into();
}

// ────────────────────────── 票券操作 ──────────────────────────

/// 切换「已使用」（手环端 HIDE_USED：标记后手环不显示这张票）
fn toggle_used(idx: usize) {
    let mut st = state::lock();
    let (name, used) = match st.tickets.get_mut(idx) {
        Some(t) => {
            t.used = !t.used;
            (t.display_name(), t.used)
        }
        None => return,
    };
    st.status = format!(
        "「{name}」已标记为{}",
        if used { "已使用（手环不显示）" } else { "未使用" }
    );
}

fn remove_ticket(idx: usize) {
    let mut st = state::lock();
    if let Some(t) = st.remove_ticket_at(idx) {
        st.status = format!("已删除「{}」", t.display_name());
    }
    st.open_ticket = None;
}

/// 给某张票导入封面（挑一张图片存进插件内存）
async fn attach_poster(idx: usize) {
    set_status("正在选择封面图片…");
    rerender();

    let picked = psys_host_v4::dialog::pick_file(
        psys_host_v4::dialog::PickConfig {
            read: true,
            copy_to: None,
        },
        psys_host_v4::dialog::FilterConfig {
            multiple: false,
            extensions: vec!["jpg".into(), "jpeg".into(), "png".into()],
            default_directory: String::new(),
            default_file_name: String::new(),
        },
    )
    .await;

    let pick = match picked {
        Ok(p) => p,
        Err(e) => {
            set_status(format!("未选择封面：{e}"));
            return;
        }
    };
    if pick.data.is_empty() {
        set_status("封面文件是空的");
        return;
    }

    // 先验证能不能解码，别把一张坏图存进去到用时才失败
    let name = pick.name.clone();
    match crate::poster::encode_poster(&pick.data, 96, 154) {
        Ok(_) => {
            let mut st = state::lock();
            if let Some(t) = st.tickets.get_mut(idx) {
                t.poster = Some(pick.data);
                t.poster_name = name.clone();
                let label = t.display_name();
                let music = t.ty == TicketType::Music;
                st.status = format!(
                    "已给「{label}」导入封面 {name}{}",
                    if music {
                        ""
                    } else {
                        "（手环只在演唱会票上显示封面，类型选「演出」才会看到）"
                    }
                );
            }
        }
        Err(e) => set_status(format!("这张图片用不了：{e}")),
    }
    rerender();
    // 封面传上去后立刻同步一次，手环详情页下次进来就能拿到
    push_quietly().await;
}

// ────────────────────────── 录入 / 编辑 ──────────────────────────

/// 把一张票摊回录入表单的字段值（编辑时用来预填）
fn form_values_for(t: &Ticket) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![
        ("code".into(), t.code.clone()),
        ("qr".into(), t.qr.clone()),
    ];
    match t.ty {
        TicketType::Music => {
            out.push(("name".into(), t.name.clone()));
            out.push(("when".into(), t.when.clone()));
            out.push(("info".into(), t.info.clone()));
            // 二维码本身就是链接时，顺便回填到「大麦链接」那格，方便改
            if t.qr.starts_with("http") {
                out.push(("link".into(), t.qr.clone()));
            }
        }
        TicketType::Train | TicketType::Flight => {
            if let Some(tr) = &t.travel {
                out.push(("from".into(), tr.from.clone()));
                out.push(("to".into(), tr.to.clone()));
                out.push(("date".into(), tr.date.clone()));
                out.push(("seat".into(), tr.seat.clone()));
                out.push(("from_time".into(), tr.from_time.clone()));
                out.push(("to_time".into(), tr.to_time.clone()));
            }
        }
        _ => {
            out.push(("brand".into(), t.brand.clone()));
            out.push(("name".into(), t.name.clone()));
        }
    }
    out
}

/// 进入编辑：把票的字段填进录入卡并展开它
fn begin_edit(idx: usize) {
    let mut st = state::lock();
    let Some(t) = st.tickets.get(idx).cloned() else {
        return;
    };
    st.form_values = form_values_for(&t);
    st.form_type = t.ty;
    st.form_poster = t.poster.clone();
    st.form_poster_name = t.poster_name.clone();
    st.form_open = true;
    st.edit_index = Some(idx);
    st.open_ticket = None;
    // 换 key → 输入框重新挂载，defaultValue 就是上面这些回填值
    st.form_key += 1;
    st.status = format!("正在编辑「{}」：改完点「保存修改」", t.display_name());
}

/// 放弃编辑
fn cancel_edit() {
    let mut st = state::lock();
    if st.edit_index.is_none() {
        return;
    }
    st.edit_index = None;
    st.form_clear();
    st.form_poster = None;
    st.form_poster_name.clear();
    st.form_type = TicketType::Meal;
    st.form_key += 1;
    st.status = "已取消编辑".into();
}

/// 表单字段：不同的票要填的东西不一样，所以字段是按类型现算的
struct FieldSpec {
    key: &'static str,
    /// 输入框里的提示词
    placeholder: &'static str,
    /// true = 独占一行；false = 两列并排（日期/座位/时刻这种短的）
    wide: bool,
}

fn spec(key: &'static str, placeholder: &'static str, wide: bool) -> FieldSpec {
    FieldSpec {
        key,
        placeholder,
        wide,
    }
}

/// 按类型给出字段与提示词（类型必选，没有"自动"这一档）
fn fields_for(ty: TicketType) -> Vec<FieldSpec> {
    match ty {
        TicketType::Meal => vec![
            spec("brand", "商家（可空，如 瑞幸 / 麦当劳）", true),
            spec("name", "餐品（可空，如 生椰拿铁）", true),
            spec("code", "取餐码（必填，如 A128）", true),
        ],
        TicketType::Package => vec![
            spec("brand", "快递 / 驿站（如 顺丰、菜鸟驿站）", true),
            spec("name", "物品（可空，如 耳机）", true),
            spec("code", "取件码（必填，如 8-2-3021）", true),
        ],
        TicketType::Voucher => vec![
            spec("brand", "商户（可空，如 星巴克）", true),
            spec("name", "券名 / 商品（可空）", true),
            spec("code", "券码（必填，核销用）", true),
        ],
        TicketType::Movie => vec![
            spec("brand", "影院（如 万达影城）", true),
            spec("name", "片名（必填）", true),
            spec("code", "取票码（必填，如 MT-88990011）", true),
        ],
        TicketType::Music => vec![
            spec("name", "演出名称（必填）", true),
            spec("when", "日期与开场（如 2026-12-20 19:30）", true),
            spec("info", "场馆 / 座位 / 票价（如 国家体育场 A3区 1280元）", true),
            spec("code", "票号（必填）", true),
            spec(
                "link",
                "大麦 / 秀动链接（可空：粘进来就当作二维码内容，手环扫码直达）",
                true,
            ),
        ],
        TicketType::Train => vec![
            spec("code", "车次（必填，如 G13）", true),
            spec("from", "出发站（北京南）", false),
            spec("to", "到达站（上海虹桥）", false),
            spec("date", "日期（2026-12-05）", false),
            spec("seat", "座位（07车12A）", false),
            spec("from_time", "出发（08:00）", false),
            spec("to_time", "到达（12:38）", false),
        ],
        TicketType::Flight => vec![
            spec("code", "航班号（必填，如 MU5101）", true),
            spec("from", "出发机场（首都T2）", false),
            spec("to", "到达机场（虹桥T2）", false),
            spec("date", "日期（2026-12-05）", false),
            spec("seat", "座位（32A）", false),
            spec("from_time", "起飞（08:00）", false),
            spec("to_time", "落地（10:20）", false),
        ],
    }
}

/// 表单的「添加」：按当前类型把字段拼成一张票
async fn submit_form() {
    let (values, ty, seq) = {
        let st = state::lock();
        (st.form_values.clone(), st.form_type, st.next_seq)
    };
    let get = |k: &str| -> String {
        values
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default()
    };

    let code = get("code");
    if code.is_empty() {
        let hint = fields_for(ty)
            .iter()
            .rev()
            .find(|f| f.key == "code")
            .map(|f| f.placeholder)
            .unwrap_or("码（必填）");
        set_status(format!("还没填码：{hint}"));
        rerender();
        return;
    }

    let mut row = Ticket {
        id: seq.to_string(),
        ty,
        code,
        qr: get("qr"),
        ..Default::default()
    };
    match ty {
        TicketType::Music => {
            row.name = get("name");
            row.when = get("when");
            row.info = get("info");
            // 大麦 / 秀动链接：没导二维码时直接拿它当二维码内容，手环扫码就能打开演出页
            if row.qr.trim().is_empty() {
                let link = get("link");
                if !link.is_empty() {
                    row.qr = link;
                }
            }
        }
        TicketType::Train | TicketType::Flight => {
            let from = get("from");
            let to = get("to");
            if !from.is_empty() || !to.is_empty() {
                row.name = format!("{from} → {to}");
            }
            row.travel = Some(crate::ticket::Travel {
                from,
                to,
                from_time: get("from_time"),
                to_time: get("to_time"),
                duration: String::new(),
                date: get("date"),
                price: String::new(),
                seat: get("seat"),
            });
        }
        _ => {
            row.brand = get("brand");
            row.name = get("name");
        }
    }

    // 演唱会票：录入卡里导入的封面一起带上（手环只在 music 票上显示封面）
    let mut has_poster = false;
    if ty == TicketType::Music {
        let (poster, poster_name) = {
            let st = state::lock();
            (st.form_poster.clone(), st.form_poster_name.clone())
        };
        if let Some(bytes) = poster.filter(|b| !b.is_empty()) {
            row.poster = Some(bytes);
            row.poster_name = poster_name;
            has_poster = true;
        }
    }

    let label = row.display_name();
    let type_label = ty.label();
    let has_qr = row.has_qr();
    {
        let mut st = state::lock();
        if let Some(idx) = st.edit_index.take() {
            // 编辑保存：id / 时间戳保留；封面是本机文件，没换图就沿用原来的
            if let Some(old) = st.tickets.get(idx).cloned() {
                if row.poster.is_none() {
                    row.poster = old.poster;
                    row.poster_name = old.poster_name;
                }
                row.id = old.id;
                row.at = old.at;
            }
            if idx < st.tickets.len() {
                st.tickets[idx] = row;
            }
            st.status = format!("已保存「{label}」的修改");
            // 编辑完就收起表单，视线回到票夹
            st.form_open = false;
        } else {
            st.add_tickets(vec![row]);
            let mut note = String::new();
            if has_qr {
                note.push_str("，带二维码");
            }
            if has_poster {
                note.push_str("，带封面");
            }
            st.status = format!("已添加「{label}」，类型{type_label}{note}");
            // 类型保留：连着录同类票时不用每次重选；表单保持展开
        }
        st.form_clear();
        st.form_poster = None;
        st.form_poster_name.clear();
        // 换 key 让输入框重新挂载（=清空）
        st.form_key += 1;
        st.open_ticket = None;
    }
    rerender();
    // 改完直接推一次：环上的票夹是插件/App 共同的真相，早推过去下一轮自动同步就不会抹掉它
    push_quietly().await;
}

/// 录入卡：给演唱会票挑一张封面图，先存着，点「添加」时一起落到票上
async fn form_poster_from_image() {
    set_status("正在选择封面图片…");
    rerender();

    let picked = psys_host_v4::dialog::pick_file(
        psys_host_v4::dialog::PickConfig {
            read: true,
            copy_to: None,
        },
        psys_host_v4::dialog::FilterConfig {
            multiple: false,
            extensions: vec!["jpg".into(), "jpeg".into(), "png".into()],
            default_directory: String::new(),
            default_file_name: String::new(),
        },
    )
    .await;

    let pick = match picked {
        Ok(p) => p,
        Err(e) => {
            set_status(format!("未选择封面：{e}"));
            rerender();
            return;
        }
    };
    if pick.data.is_empty() {
        set_status("封面图片是空的");
        rerender();
        return;
    }

    // 先试压一张，确认这张图能用，别等加到票上才发现解不了
    match crate::poster::encode_poster(&pick.data, 96, 154) {
        Ok(_) => {
            let name = pick.name.clone();
            {
                let mut st = state::lock();
                st.form_poster = Some(pick.data);
                st.form_poster_name = name.clone();
            }
            set_status(format!("封面已就绪：{name} —— 点「添加」保存这张票"));
        }
        Err(e) => set_status(format!("这张图片用不了：{e}")),
    }
    rerender();
}

/// 录入卡：从图片里识别二维码，结果先存进表单草稿（form_values["qr"]），
/// 点「添加」时才真正落到票上。输入框是页面上读不回值的，所以这块只给按钮 + 状态行。
async fn form_qr_from_image() {
    set_status("正在选择二维码图片…");
    rerender();

    let picked = psys_host_v4::dialog::pick_file(
        psys_host_v4::dialog::PickConfig {
            read: true,
            copy_to: None,
        },
        psys_host_v4::dialog::FilterConfig {
            multiple: false,
            extensions: vec!["jpg".into(), "jpeg".into(), "png".into()],
            default_directory: String::new(),
            default_file_name: String::new(),
        },
    )
    .await;

    let pick = match picked {
        Ok(p) => p,
        Err(e) => {
            set_status(format!("未选择图片：{e}"));
            rerender();
            return;
        }
    };
    if pick.data.is_empty() {
        set_status("图片是空的");
        rerender();
        return;
    }

    match crate::qr::decode_qr_bytes(&pick.data) {
        Ok(text) => {
            let short = crate::qr::preview(&text);
            state::lock().form_set("qr", text);
            tracing::info!("录入卡二维码识别成功：{short}");
            set_status(format!("已识别二维码：{short} —— 点「添加」保存这张票"));
        }
        Err(e) => {
            tracing::warn!("二维码识别失败（{}）：{e}", pick.name);
            set_status(format!("{e}：换一张截图再试，或加完票后在票券里手动填"));
        }
    }
    rerender();
}

/// 给某张票从图片导入二维码（手环自己渲染二维码，插件只存内容字符串）。
/// 与 App 端一致：整图先试，不行再按 6 个候选区块试，每块正相反相各一次。
async fn qr_from_image_for(idx: usize) {
    set_status("正在选择二维码图片…");
    rerender();

    let picked = psys_host_v4::dialog::pick_file(
        psys_host_v4::dialog::PickConfig {
            read: true,
            copy_to: None,
        },
        psys_host_v4::dialog::FilterConfig {
            multiple: false,
            extensions: vec!["jpg".into(), "jpeg".into(), "png".into()],
            default_directory: String::new(),
            default_file_name: String::new(),
        },
    )
    .await;

    let pick = match picked {
        Ok(p) => p,
        Err(e) => {
            set_status(format!("未选择图片：{e}"));
            rerender();
            return;
        }
    };
    if pick.data.is_empty() {
        set_status("图片是空的");
        rerender();
        return;
    }

    match crate::qr::decode_qr_bytes(&pick.data) {
        Ok(text) => {
            let short = crate::qr::preview(&text);
            let label = {
                let mut st = state::lock();
                match st.tickets.get_mut(idx) {
                    Some(t) => {
                        t.qr = text;
                        let name = t.display_name();
                        st.status = format!("「{name}」已导入二维码：{short}");
                        name
                    }
                    None => String::new(),
                }
            };
            tracing::info!("二维码导入成功：{label} → {short}");
            rerender();
            push_quietly().await;
        }
        Err(e) => {
            tracing::warn!("二维码识别失败（{}）：{e}", pick.name);
            set_status(format!("{e}：换一张二维码更清楚的截图再试"));
            rerender();
        }
    }
}

/// 清掉某张票的二维码
async fn clear_ticket_qr(idx: usize) {
    {
        let mut st = state::lock();
        if let Some(t) = st.tickets.get_mut(idx) {
            t.qr.clear();
            st.status = format!("「{}」的二维码已清除", t.display_name());
        }
    }
    rerender();
    push_quietly().await;
}

/// 改完票券（二维码 / 封面）后自动重推一次，免得用户还要手点
async fn push_quietly() {
    let (has_ticket, has_device) = {
        let st = state::lock();
        (!st.pushable().is_empty(), !st.devices.is_empty())
    };
    if !has_ticket || !has_device {
        return;
    }
    let outcome = crate::push::push_selected().await;
    state::lock().push_status = format!("已自动同步：{}", outcome.message());
    rerender_for_band();
}

async fn add_from_clipboard() {
    // 有 clipboard 能力就直接读系统剪贴板；没有就提示用输入框粘贴
    #[cfg(feature = "clipboard")]
    {
        let text = match psys_host_v4::clipboard::read_text().await {
            Ok(t) => t,
            Err(e) => {
                set_status(format!(
                    "读剪贴板失败（{e}）：可以点「手动添加」把内容粘到输入框里"
                ));
                rerender();
                return;
            }
        };
        if text.trim().is_empty() {
            set_status("剪贴板是空的");
            rerender();
            return;
        }
        // 剪贴板里常是一大段订单文字：从中挑出像码的片段，挑不到就整行当码
        let normalized = normalize_clipboard(&text);
        let seq = state::lock().next_seq;
        match crate::ticket::parse_manual_input(&normalized, seq) {
            Ok(rows) => {
                let n = rows.len();
                let mut st = state::lock();
                st.add_tickets(rows);
                st.open_ticket = None;
                st.status = format!("已从剪贴板添加 {n} 张票");
            }
            Err(e) => set_status(format!("剪贴板里没认出票券：{e}")),
        }
        rerender();
    }
    #[cfg(not(feature = "clipboard"))]
    {
        set_status("这个构建没有剪贴板能力：点「手动添加」，把内容粘进输入框再点添加");
        rerender();
    }
}

/// 把任意自由文本收敛成「一行一张、竖线分隔」的形态。
/// 只有带 clipboard 能力的构建用到它（没有 clipboard 时这里是死代码）。
#[allow(dead_code)]
fn normalize_clipboard(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        // 行内已经有分隔符：原样交给解析器
        if line.contains('|') || line.contains('｜') || line.contains('\t') {
            out.push(line.to_string());
            continue;
        }
        // 否则抓这一行里最长的「数字/字母」串当码，整行当品牌线索
        let code = line
            .split(|c: char| !(c.is_alphanumeric()))
            .filter(|s| s.chars().any(|c| c.is_ascii_digit()))
            .max_by_key(|s| s.len())
            .map(|s| s.to_string());
        match code {
            Some(code) if code.chars().count() >= 3 => {
                out.push(format!("{}|{}", line, code));
            }
            _ => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

// ────────────────────────── 推送 ──────────────────────────

async fn push_flow() {
    {
        let st = state::lock();
        if st.selected_addr.is_none() || st.devices.is_empty() {
            drop(st);
            set_status("没有已连接的手环，请先在 AstroBox 里连接设备");
            rerender();
            return;
        }
        if st.pushable().is_empty() {
            drop(st);
            set_status("票夹里还没有能推的票（需要有码）");
            rerender();
            return;
        }
    }
    state::lock().push_status = "正在推送…".into();
    rerender();

    let outcome = crate::push::push_selected().await;
    tracing::info!(
        "整表推送：{} 张（截断 {} 张），目标 {} 台，成功 {} 台",
        outcome.count,
        outcome.skipped,
        outcome.targets,
        outcome.ok
    );
    let sent = outcome.ok > 0;
    let msg = outcome.message();
    {
        let mut st = state::lock();
        st.push_status = if sent {
            format!("{msg}　等手环回执…")
        } else {
            msg
        };
        if let Some(t) = st.ack_timer.take() {
            psys_host_v4::timer::clear_timer(t);
        }
        st.ack_waiting = sent;
        st.ack_token = state::now_ms();
        if sent {
            // 快应用的 interconnect 只有「票灵阁」在前台运行时才通：
            // 三秒没回执就提示用户先把表上的应用打开。
            let payload = format!("{ACK_TIMEOUT_PREFIX}{}", st.ack_token);
            st.ack_timer = Some(psys_host_v4::timer::set_timeout(ACK_TIMEOUT_MS, &payload));
        }
    }
    crate::push::register_recv_on_connected_devices().await;
    rerender();
}

/// 等回执的时长 + 定时器 payload 前缀
pub const ACK_TIMEOUT_PREFIX: &str = "piaolingge_ack_timeout:";
pub const ACK_TIMEOUT_MS: u64 = 3000;
/// 自动同步（定期向手环要票夹）的定时器 payload 与间隔
pub const POLL_PAYLOAD: &str = "band_poll";
pub const POLL_INTERVAL_MS: u64 = 60_000;
pub const EVENT_TOGGLE_POLL: &str = "pg_toggle_poll";

/// 推完迟迟没有 ack：说明手环上的应用没在前台（通道不通）。
/// 这时候顺手把「票灵阁」拉起来——它启动后会自己发 request，插件回推整表。
pub async fn on_ack_timeout(token: u64) {
    let target = {
        let mut st = state::lock();
        if !st.ack_waiting || st.ack_token != token {
            None
        } else {
            st.ack_waiting = false;
            st.ack_timer = None;
            st.selected_addr.clone().or_else(|| st.devices.first().map(|(a, _)| a.clone()))
        }
    };
    let Some(addr) = target else { return };
    tracing::warn!("推送后 3 秒内没有收到手环回执，尝试拉起手环上的「票灵阁」");

    let msg = match crate::push::launch_band_app(&addr).await {
        Ok(()) => {
            tracing::info!("已拉起手环上的「票灵阁」，等它自己来要数据");
            "已发出，3 秒没回执 → 已替你打开手表上的「票灵阁」，它启动时会自动拉取一次".to_string()
        }
        Err(e) => {
            tracing::warn!("拉起「票灵阁」失败：{e}");
            format!("已发出，但手环没回执：{e}。先在手表上打开「票灵阁」再点推送")
        }
    };
    {
        let mut st = state::lock();
        st.push_status = msg;
    }
    rerender_for_band();
}

async fn clear_band_flow() {
    state::lock().push_status = "正在清空票夹…".into();
    rerender();
    let (sent, msg) = crate::push::clear_band().await;
    {
        let mut st = state::lock();
        if sent {
            // 插件票夹是「手环票夹」的镜像：只清手环、不清本地，
            // 下一轮自动同步（或手环来要数据）就会把本地这些票又推回去。
            st.tickets.clear();
            st.open_ticket = None;
            st.edit_index = None;
            st.poster_cache.clear();
            st.band_deleted.clear();
            st.band_status = "票夹已清空".into();
            st.push_status = format!("{msg} ✓　插件里的票夹也一起清空了");
        } else {
            st.push_status = msg;
        }
    }
    rerender();
}

/// 把手环里现有的票读回插件票夹（rpk 侧 action=export 应答）
async fn read_band_flow() {
    let selected = {
        let st = state::lock();
        st.selected_addr
            .clone()
            .or_else(|| st.devices.first().map(|(a, _)| a.clone()))
    };
    let Some(addr) = selected else {
        state::lock().push_status = "没有已连接的手环".into();
        rerender();
        return;
    };
    state::lock().push_status = "正在向手环读取票夹…（手环上的「票灵阁」需要是打开过的）".into();
    rerender();
    match crate::push::request_export(&addr).await {
        Ok(()) => tracing::info!("已向手环请求导出票夹"),
        Err(e) => {
            state::lock().push_status = format!("请求失败：{e}");
            rerender();
        }
    }
}

/// 查询已连接设备；原选择失效时自动选第一台。
/// 设备列表没变就不重渲染——15 秒一次的定时刷新每次都重建 UI 会让人觉得卡。
pub async fn refresh_devices() {
    let devices = crate::push::connected_devices().await;
    let (changed, retarget) = {
        let mut st = state::lock();
        let next: Vec<(String, String)> = devices
            .iter()
            .map(|d| (d.addr.clone(), d.name.clone()))
            .collect();
        let changed = next != st.devices;
        st.devices = next;
        let still = st
            .selected_addr
            .as_ref()
            .map(|a| st.devices.iter().any(|(addr, _)| addr == a))
            .unwrap_or(false);
        let mut retarget = None;
        if !still {
            // 原来那台掉线了：改选第一台，并且必须让它重新发一次票夹
            match st.devices.first().cloned() {
                Some((addr, name)) => {
                    let differed = st.selected_addr.as_deref() != Some(addr.as_str());
                    st.selected_addr = Some(addr.clone());
                    if differed {
                        retarget = Some((addr, name));
                    }
                }
                None => st.selected_addr = None,
            }
        }
        (changed || retarget.is_some(), retarget)
    };
    if changed {
        // 设备变动（比如手环重连）也不能在用户打字时把界面重画一遍
        rerender_for_band();
    }
    if let Some((addr, name)) = retarget {
        adopt_device(addr, name).await;
    }
}

// ────────────────────────── 渲染 ──────────────────────────

fn text(content: &str, size: u32, color: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::P, Some(content))
        .size(size)
        .text_color(color)
}

fn card() -> ui::Element {
    ui::Element::new(ui::ElementType::Div, None)
        .flex()
        .flex_direction(ui::FlexDirection::Column)
        .width_full()
        .bg(CARD)
        .radius(18)
        .padding(16)
        .gap(6)
}

fn action_button(label: &str, event_id: &str, bg: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Button, Some(label))
        .on(ui::Event::Click, event_id)
        .width_full()
        .height(50)
        .bg(bg)
        .radius(18)
        .padding_left(20)
        .size(15)
        .text_color(WHITE)
        .prop("text-align", "left")
}

/// 行内小按钮（票券操作面板、输入框下方那种）
fn small_button(label: &str, event_id: &str, bg: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Button, Some(label))
        .on(ui::Event::Click, event_id)
        .width_full()
        .height(40)
        .bg(bg)
        .radius(12)
        .size(13)
        .text_color(WHITE)
}

fn type_short(t: TicketType) -> &'static str {
    match t {
        TicketType::Music => "演出",
        TicketType::Movie => "电影",
        TicketType::Train => "火车",
        TicketType::Flight => "飞机",
        TicketType::Voucher => "核销",
        TicketType::Meal => "取餐",
        TicketType::Package => "取件",
    }
}

/// 类型选择：七种类型，两行（四个 + 三个）
fn type_pills(selected: TicketType) -> ui::Element {
    let mut entries: Vec<(String, String, bool)> = Vec::new();
    for (i, t) in TicketType::all().into_iter().enumerate() {
        entries.push((
            type_short(t).to_string(),
            format!("{EVENT_FORM_TYPE_PREFIX}{i}"),
            selected == t,
        ));
    }

    let mut rows = ui::Element::new(ui::ElementType::Div, None)
        .flex()
        .flex_direction(ui::FlexDirection::Column)
        .width_full()
        .gap(6)
        .margin_top(4);

    for chunk in entries.chunks(4) {
        let mut row = ui::Element::new(ui::ElementType::Div, None)
            .flex()
            .flex_direction(ui::FlexDirection::Row)
            .width_full()
            .gap(6);
        for (label, event_id, active) in chunk {
            row = row.child(
                ui::Element::new(ui::ElementType::Button, Some(label))
                    .on(ui::Event::Click, event_id)
                    .flex_grow(1.0)
                    .height(34)
                    .bg(if *active { BLUE } else { BG })
                    .radius(10)
                    .size(12)
                    .text_color(if *active { WHITE } else { MUTED }),
            );
        }
        rows = rows.child(row);
    }
    rows
}

/// 票夹里一行要显示的东西
struct TicketRow {
    title: String,
    sub: String,
    used: bool,
    has_poster: bool,
    has_qr: bool,
    code: String,
    type_label: String,
    /// 只有演唱会票会用手环的封面版式，别的类型不给「上传封面」入口
    is_music: bool,
}

/// 渲染前先把状态拷出来，构建 UI 期间不再持锁
struct Snapshot {
    devices: Vec<(String, String)>,
    selected: Option<String>,
    tickets: Vec<TicketRow>,
    total: usize,
    pushable: usize,
    cap: usize,
    status: String,
    push_status: String,
    band_status: String,
    poster_status: String,
    form_open: bool,
    form_type: TicketType,
    form_key: u64,
    open_ticket: Option<usize>,
    /// 录入卡里已经「导入」好的二维码内容（为空表示还没导入）
    form_qr: String,
    /// 录入卡里已经导入的封面文件名（空表示还没导入）
    form_poster_name: String,
    /// 自动同步开关 + 上次同步的文案
    poll_enabled: bool,
    last_sync_text: String,
    /// 录入表单的字段值（编辑时用来做 defaultValue 预填）
    form_values: Vec<(String, String)>,
    /// 正在编辑的票券下标
    edit_index: Option<usize>,
}

fn snapshot(st: &AppState) -> Snapshot {
    Snapshot {
        devices: st.devices.clone(),
        selected: st.selected_addr.clone(),
        tickets: st
            .tickets
            .iter()
            .map(|t| TicketRow {
                title: t.display_name(),
                sub: format!("{} · {}", t.ty.label(), t.code),
                used: t.used,
                has_poster: t.has_poster(),
                has_qr: t.has_qr(),
                code: t.code.clone(),
                type_label: t.ty.label().to_string(),
                is_music: t.ty == TicketType::Music,
            })
            .collect(),
        total: st.tickets.len(),
        pushable: st.pushable().len(),
        cap: st.cap(),
        status: st.status.clone(),
        push_status: st.push_status.clone(),
        band_status: st.band_status.clone(),
        poster_status: st.poster_status.clone(),
        form_open: st.form_open,
        form_type: st.form_type,
        form_key: st.form_key,
        open_ticket: st.open_ticket,
        form_qr: st
            .form_values
            .iter()
            .find(|(k, _)| k == "qr")
            .map(|(_, v)| v.clone())
            .unwrap_or_default(),
        form_poster_name: st.form_poster_name.clone(),
        poll_enabled: st.poll_enabled,
        last_sync_text: ago_text(st.last_sync_ms),
        form_values: st.form_values.clone(),
        edit_index: st.edit_index,
    }
}

/// 「上次同步」的人话文案
fn ago_text(ms: u64) -> String {
    if ms == 0 {
        return "还没同步过".into();
    }
    let now = state::now_ms();
    let secs = now.saturating_sub(ms) / 1000;
    if secs < 60 {
        "刚刚".into()
    } else if secs < 3600 {
        format!("{} 分钟前", secs / 60)
    } else if secs < 86400 {
        format!("{} 小时前", secs / 3600)
    } else {
        format!("{} 天前", secs / 86400)
    }
}

pub fn build_main_ui() -> ui::Element {
    let snap = snapshot(&state::lock());

    let mut root = ui::Element::new(ui::ElementType::Div, None)
        .flex()
        .flex_direction(ui::FlexDirection::Column)
        .width_full()
        .height_full()
        .bg(BG)
        .padding(16);

    // ── 手环 ──
    let mut device_card = card()
        .relative()
        .child(text("手环", 16, WHITE))
        .child(text(
            if snap.devices.is_empty() {
                "未发现设备，请先在 AstroBox 中连接手环"
            } else {
                "点一下切换目标手环：票夹只跟这台同步，切过去会自动重新拉一次"
            },
            12,
            MUTED,
        ))
        .child(
            ui::Element::new(ui::ElementType::Button, Some("刷新"))
                .on(ui::Event::Click, EVENT_REFRESH_DEVICES)
                .absolute()
                .top(14)
                .right(14)
                .z_index(1)
                .width(80)
                .height(32)
                .bg(BLUE)
                .radius(16)
                .size(13)
                .text_color(WHITE),
        );

    if snap.devices.is_empty() {
        device_card = device_card.child(
            ui::Element::new(ui::ElementType::Div, None)
                .width_full()
                .bg(BG)
                .radius(12)
                .padding(12)
                .margin_top(4)
                .child(text("未连接设备", 14, RED)),
        );
    } else {
        for (i, (addr, name)) in snap.devices.iter().enumerate() {
            let is_sel = snap.selected.as_deref() == Some(addr.as_str());
            let (row_bg, color, mark) = if is_sel {
                (CARD_HI, WHITE, " ✓")
            } else {
                (BG, MUTED, "")
            };
            device_card = device_card.child(
                ui::Element::new(ui::ElementType::Div, None)
                    .flex()
                    .flex_direction(ui::FlexDirection::Row)
                    .align_center()
                    .width_full()
                    .bg(row_bg)
                    .radius(12)
                    .padding(12)
                    .margin_top(4)
                    .on(ui::Event::Click, &format!("{EVENT_DEVICE_PICK_PREFIX}{i}"))
                    .child(text(&format!("{name}{mark}"), 14, color)),
            );
        }
    }
    root = root.child(device_card.margin_bottom(12));

    // ── 票夹 ──
    let list_subtitle: String = if snap.total == 0 {
        "还没有票券".to_string()
    } else if snap.total > snap.cap {
        format!(
            "共 {} 张，手环可存 {} 张（推送时按顺序取前 {} 张）",
            snap.total, snap.cap, snap.cap
        )
    } else {
        format!("共 {} 张，可推送", snap.total)
    };
    let mut list_card = card()
        .child(text("票夹", 16, WHITE))
        .child(text(&list_subtitle, 12, MUTED));

    if snap.tickets.is_empty() {
        list_card = list_card.child(
            ui::Element::new(ui::ElementType::Div, None)
                .width_full()
                .bg(BG)
                .radius(12)
                .padding(12)
                .margin_top(4)
                .child(text("用下面的「手动添加」或「从剪贴板添加」录入", 12, MUTED)),
        );
    } else {
        for (i, row) in snap.tickets.iter().enumerate() {
            let mut marks = Vec::new();
            if row.used {
                marks.push("已使用".to_string());
            }
            if row.has_poster {
                marks.push("有封面".to_string());
            }
            if row.has_qr {
                marks.push("有二维码".to_string());
            }
            let line1 = if marks.is_empty() {
                row.title.clone()
            } else {
                format!("{}（{}）", row.title, marks.join(" · "))
            };
            let is_open = snap.open_ticket == Some(i);
            list_card = list_card.child(
                ui::Element::new(ui::ElementType::Div, None)
                    .flex()
                    .flex_direction(ui::FlexDirection::Column)
                    .width_full()
                    .bg(if is_open { CARD_HI } else { BG })
                    .radius(12)
                    .padding(12)
                    .margin_top(4)
                    .gap(4)
                    .on(ui::Event::Click, &format!("{EVENT_TICKET_PREFIX}{i}"))
                    .child(text(&line1, 14, if row.used { MUTED } else { WHITE }))
                    .child(text(&row.sub, 12, MUTED)),
            );
            // 展开的操作面板
            if is_open {
                let mut panel = ui::Element::new(ui::ElementType::Div, None)
                    .flex()
                    .flex_direction(ui::FlexDirection::Column)
                    .width_full()
                    .bg(BG)
                    .radius(12)
                    .padding(12)
                    .margin_top(4)
                    .gap(6)
                    .child(text(
                        &format!("码：{}　类型：{}", row.code, row.type_label),
                        12,
                        MUTED,
                    ))
                    .child(text(
                        &format!(
                            "二维码：{}{}",
                            if row.has_qr { "已设置" } else { "未设置" },
                            // 封面只有演唱会票有，别的类型别提这茬
                            if row.is_music {
                                format!(
                                    "　封面：{}",
                                    if row.has_poster { "已导入" } else { "未导入" }
                                )
                            } else {
                                String::new()
                            }
                        ),
                        12,
                        MUTED,
                    ))
                    .child(small_button(
                        if row.used { "标记未使用" } else { "标记已使用" },
                        &format!("{EVENT_TK_USED_PREFIX}{i}"),
                        CARD_HI,
                    ))
                    .child(small_button(
                        "编辑",
                        &format!("{EVENT_TK_EDIT_PREFIX}{i}"),
                        CARD_HI,
                    ));

                // 二维码：点按钮导入图片（解码器会按整图 + 六个候选区块去找，正相反相都试）
                panel = panel.child(small_button(
                    if row.has_qr {
                        "重新导入二维码"
                    } else {
                        "导入二维码图片"
                    },
                    &format!("{EVENT_TK_QR_IMG_PREFIX}{i}"),
                    CARD_HI,
                ));
                if row.has_qr {
                    panel = panel.child(small_button(
                        "清除二维码",
                        &format!("{EVENT_TK_QR_CLR_PREFIX}{i}"),
                        CARD,
                    ));
                }

                // 封面入口只给演唱会票：手环只在 music 票上渲染封面
                if row.is_music {
                    panel = panel.child(small_button(
                        if row.has_poster { "换封面" } else { "上传封面" },
                        &format!("{EVENT_TK_POSTER_PREFIX}{i}"),
                        CARD_HI,
                    ));
                }

                panel = panel
                    .child(small_button(
                        "删除这张",
                        &format!("{EVENT_TK_DEL_PREFIX}{i}"),
                        RED,
                    ))
                    .child(small_button(
                        "收起",
                        &format!("{EVENT_TK_CLOSE_PREFIX}{i}"),
                        CARD,
                    ));
                list_card = list_card.child(panel);
            }
        }
    }
    root = root.child(list_card.margin_bottom(12));

    // ── 录入 / 编辑（页面内输入框：宿主没实现 Input 这个 dialog 组合）──
    let paste_label = if cfg!(feature = "clipboard") {
        "从剪贴板添加"
    } else {
        "粘贴文本添加"
    };
    let editing = snap.edit_index.is_some();
    let form_hint = match snap.form_type {
        TicketType::Train | TicketType::Flight => {
            "行程填得越全，手环上的行程卡越完整（时刻留空由手环自己算时长）"
        }
        TicketType::Music => "演出票才显示封面：加完票点它 → 「上传封面」",
        _ => "「码」必填，其余可空",
    };
    let mut input_card = card()
        .child(text(if editing { "编辑票券" } else { "录入" }, 16, WHITE))
        .child(text(
            if editing {
                "改完点「保存修改」；想放弃就点「取消编辑」"
            } else {
                form_hint
            },
            12,
            MUTED,
        ));

    if snap.form_open {
        let key = snap.form_key;
        // 用 defaultValue 而不是 value：宿主把它透传给 React 的 defaultValue
        // （只在挂载时生效），所以既能预填、又不会被"受控但没 onChange"变成只读。
        // 传 value 的后果前面踩过：文字打不进去。
        let field = |f: &FieldSpec| {
            let current = snap
                .form_values
                .iter()
                .find(|(k, _)| k == f.key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            ui::Element::new(ui::ElementType::Input, None)
                .on(
                    ui::Event::Input,
                    &format!("{EVENT_FORM_FIELD_PREFIX}{}", f.key),
                )
                .width_full()
                .height(44)
                .bg(BG)
                .radius(12)
                .padding(12)
                .margin_top(6)
                .size(14)
                .text_color(WHITE)
                // key 里带 form_key：加完/编辑完换 key，输入框重新挂载
                .prop("key", &format!("{}-{key}", f.key))
                .prop("defaultValue", &current)
                .prop("placeholder", f.placeholder)
        };

        // 类型选择放在字段前面：先选类型，字段与提示词跟着变
        input_card = input_card
            .child(text("类型", 12, MUTED).margin_top(8))
            .child(type_pills(snap.form_type));

        // 一行一个的字段
        for f in fields_for(snap.form_type).iter().filter(|f| f.wide) {
            input_card = input_card.child(field(f));
        }

        // 两列并排的字段（日期 / 座位 / 时刻）
        let all = fields_for(snap.form_type);
        let narrow: Vec<&FieldSpec> = all.iter().filter(|f| !f.wide).collect();
        for pair in narrow.chunks(2) {
            let mut row = ui::Element::new(ui::ElementType::Div, None)
                .flex()
                .flex_direction(ui::FlexDirection::Row)
                .width_full();
            for (idx, f) in pair.iter().enumerate() {
                let mut wrap = ui::Element::new(ui::ElementType::Div, None)
                    .flex()
                    .flex_direction(ui::FlexDirection::Column)
                    .width_half();
                wrap = if idx == 0 {
                    wrap.padding_right(4)
                } else {
                    wrap.padding_left(4)
                };
                row = row.child(wrap.child(field(f)));
            }
            input_card = input_card.child(row);
        }

        // 二维码：不给人打字，点按钮从截图里导入
        let qr_status = if snap.form_qr.trim().is_empty() {
            "二维码：未导入（可不导入，先加票也行）".to_string()
        } else {
            format!("二维码已就绪：{}", crate::qr::preview(snap.form_qr.trim()))
        };
        input_card = input_card
            .child(text("二维码", 12, MUTED).margin_top(8))
            .child(text(&qr_status, 12, MUTED))
            .child(small_button("从图片导入二维码", EVENT_FORM_QR_IMAGE, CARD_HI));
        if !snap.form_qr.trim().is_empty() {
            input_card =
                input_card.child(small_button("清除二维码", EVENT_FORM_QR_RESET, CARD));
        }

        // 演唱会票才会用手环的封面版式：这里给一张「导入封面」的入口
        if snap.form_type == TicketType::Music {
            let poster_status = if snap.form_poster_name.is_empty() {
                "封面：未导入（可不导入，加完票再点「上传封面」也行）".to_string()
            } else {
                format!("封面已就绪：{}", snap.form_poster_name)
            };
            input_card = input_card
                .child(text("封面", 12, MUTED).margin_top(8))
                .child(text(&poster_status, 12, MUTED))
                .child(small_button(
                    "导入封面图片",
                    EVENT_FORM_POSTER_IMAGE,
                    CARD_HI,
                ));
            if !snap.form_poster_name.is_empty() {
                input_card =
                    input_card.child(small_button("清除封面", EVENT_FORM_POSTER_RESET, CARD));
            }
        }

        input_card = input_card.child(
            ui::Element::new(ui::ElementType::Div, None)
                .flex()
                .flex_direction(ui::FlexDirection::Row)
                .width_full()
                .margin_top(8)
                .child(
                    ui::Element::new(ui::ElementType::Div, None)
                        .flex()
                        .flex_direction(ui::FlexDirection::Row)
                        .width_half()
                        .padding_right(4)
                        .child(small_button(
                            if editing { "保存修改" } else { "添加" },
                            EVENT_FORM_ADD,
                            BLUE,
                        )),
                )
                .child(
                    ui::Element::new(ui::ElementType::Div, None)
                        .flex()
                        .flex_direction(ui::FlexDirection::Row)
                        .width_half()
                        .padding_left(4)
                        .child(if editing {
                            small_button("取消编辑", EVENT_FORM_CANCEL, CARD_HI)
                        } else {
                            small_button("清空", EVENT_FORM_CLEAR, CARD_HI)
                        }),
                ),
        );
    }

    input_card = input_card.child(
        ui::Element::new(ui::ElementType::Div, None)
            .flex()
            .flex_direction(ui::FlexDirection::Column)
            .width_full()
            .gap(8)
            .margin_top(6)
            .child(action_button(
                if snap.form_open {
                    "收起输入框"
                } else {
                    "手动添加"
                },
                EVENT_FORM_TOGGLE,
                CARD_HI,
            ))
            .child(action_button(paste_label, EVENT_ADD_CLIPBOARD, CARD_HI)),
    );
    root = root.child(input_card.margin_bottom(12));

    // ── 推送 ──
    root = root
        .child(
            action_button(
                &format!("推送到手环（{} 张）", snap.pushable.min(snap.cap)),
                EVENT_PUSH,
                BLUE,
            )
            .margin_bottom(12),
        )
        .child(action_button("从手环读取票夹", EVENT_READ_BAND, CARD_HI).margin_bottom(12))
        .child(
            text(
                &format!(
                    "自动同步：{}（每 60 秒向手环要一次票夹）　上次：{}",
                    if snap.poll_enabled { "开" } else { "关" },
                    snap.last_sync_text
                ),
                12,
                MUTED,
            )
            .margin_bottom(6),
        )
        .child(
            small_button(
                if snap.poll_enabled {
                    "关闭自动同步"
                } else {
                    "开启自动同步"
                },
                EVENT_TOGGLE_POLL,
                CARD,
            )
            .margin_bottom(12),
        )
        .child(text(
            "「清空」会把手环和插件里的票一起清掉（插件票夹＝手环票夹，只清一边下一轮又会同步回来）。",
            12,
            MUTED,
        ).margin_bottom(8))
        .child(action_button("清空票夹（手环 + 插件）", EVENT_CLEAR_BAND, CARD_HI));

    // ── 状态 ──
    let statuses: Vec<(&str, &String)> = [
        ("票夹", &snap.status),
        ("推送", &snap.push_status),
        ("手环", &snap.band_status),
        ("封面", &snap.poster_status),
    ]
    .into_iter()
    .filter(|(_, v)| !v.trim().is_empty())
    .collect();
    if !statuses.is_empty() {
        let mut status_card = card().margin_top(12).child(text("状态", 16, WHITE));
        for (label, value) in statuses {
            status_card = status_card.child(text(&format!("{label}：{value}"), 12, MUTED));
        }
        root = root.child(status_card);
    }

    root = root
        .child(text("", 8, WHITE).margin_top(12))
        .child(text(
            "推送后在手环上打开「票灵阁」查看；应用启动时也会主动向本插件索要票夹。",
            12,
            MUTED,
        ))
        .child(text(
            "在手环上左滑删除的票，会同步从这里的票夹移除（重新推送不会再出现）。",
            12,
            MUTED,
        ))
        .child(text(
            "「已使用」的票手环不显示——用完之后标记一下，列表就干净了。",
            12,
            MUTED,
        ))
        .child(text(
            "多台手环同时连着时，票夹只对应上面打 ✓ 的那台；换手环会重新拉一次它的票夹。",
            12,
            MUTED,
        ));

    root
}

pub fn render_main_ui(element_id: &str) {
    state::lock().root_element_id = Some(element_id.to_string());
    astrobox_ng_wit::spawn(async {
        refresh_devices().await;
        crate::push::register_recv_on_connected_devices().await;
        let first = {
            let mut st = state::lock();
            let first = !st.device_timer_started;
            st.device_timer_started = true;
            first
        };
        if first {
            psys_host_v4::timer::set_interval(15000, "device_refresh");
            // 自动同步：定期向手环要一次票夹（手机 App 推到环上的票会经过这里进插件）
            psys_host_v4::timer::set_interval(POLL_INTERVAL_MS, POLL_PAYLOAD);
        }
        // 打开页面就把票夹对齐手环：手环那边可能已经被 App 改过、或者换了另一台设备，
        // 不主动要一次就会拿着旧数据去推。
        let target = {
            let st = state::lock();
            match st.selected_addr.clone() {
                Some(addr) if !st.sync_waiting => st
                    .devices
                    .iter()
                    .find(|(a, _)| *a == addr)
                    .cloned(),
                _ => None,
            }
        };
        if let Some((addr, name)) = target {
            request_sync_now(&addr, &name).await;
        }
    });
    psys_host_v4::ui::render(element_id, build_main_ui());
}

pub fn rerender() {
    let root = state::lock().root_element_id.clone();
    if let Some(id) = root {
        psys_host_v4::ui::render(&id, build_main_ui());
    }
}

/// 手环消息 / 设备变动引起的重渲染：**录入表单开着时一律跳过**。
/// 宿主每重画一次，输入框里的字就没了（元素是重新挂上去的），所以编辑期间
/// 只记一个「待重画」标记，等用户收起表单或点按钮时自然会重画。
pub fn rerender_for_band() {
    {
        let mut st = state::lock();
        if st.form_open {
            st.pending_rerender = true;
            return;
        }
        st.pending_rerender = false;
    }
    rerender();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_line_gets_code() {
        let out = normalize_clipboard("瑞幸咖啡 取餐码 A1289");
        assert!(out.contains("A1289"), "got {out}");
        assert!(out.contains('|'));
    }

    #[test]
    fn clipboard_pipe_kept() {
        let out = normalize_clipboard("瑞幸|A128");
        assert_eq!(out, "瑞幸|A128");
    }

    #[test]
    fn clipboard_without_digits_kept_raw() {
        let out = normalize_clipboard("hello");
        assert_eq!(out, "hello");
    }

    #[test]
    fn input_payload_parses_json_and_raw() {
        assert_eq!(parse_input_value(r#"{"type":"input","value":"瑞幸|A1"}"#), "瑞幸|A1");
        assert_eq!(parse_input_value("裸字符串"), "裸字符串");
        assert_eq!(parse_input_value(""), "");
    }

    /// 类型识别
    #[test]
    fn three_fields_build_a_ticket() {
        let ty = crate::ticket::TicketType::infer("顺丰  取件码  882314567890");
        assert_eq!(ty, crate::ticket::TicketType::Package);
        let ty = crate::ticket::TicketType::infer("大麦 五月天 A3");
        assert_eq!(ty, crate::ticket::TicketType::Music);
        let ty = crate::ticket::TicketType::infer("瑞幸 生椰拿铁 A128");
        assert_eq!(ty, crate::ticket::TicketType::Meal);
    }

    fn keys(ty: TicketType) -> Vec<&'static str> {
        fields_for(ty).iter().map(|f| f.key).collect()
    }

    fn placeholder_of(ty: TicketType, key: &str) -> String {
        fields_for(ty)
            .into_iter()
            .find(|f| f.key == key)
            .map(|f| f.placeholder.to_string())
            .unwrap_or_default()
    }

    /// 不同票型的字段集合不一样（类型必选，没有"自动"这一档）
    #[test]
    fn fields_differ_per_type() {
        // 取餐码：商家 / 餐品 / 码（二维码靠导入，不是输入框）
        assert_eq!(keys(TicketType::Meal), vec!["brand", "name", "code"]);
        // 任何票型都不该把二维码做成输入框
        for t in TicketType::all() {
            assert!(
                !keys(t).contains(&"qr"),
                "{} 不该有 qr 输入框",
                t.label()
            );
        }
        // 火车票：必须有行程字段，且不该出现品牌
        let train = keys(TicketType::Train);
        for k in ["code", "from", "to", "date", "seat", "from_time", "to_time"] {
            assert!(train.contains(&k), "火车票缺少字段 {k}: {train:?}");
        }
        assert!(!train.contains(&"brand"), "火车票不该有品牌字段");
        // 演唱会：场次与场馆信息
        let music = keys(TicketType::Music);
        assert!(music.contains(&"when") && music.contains(&"info"));
        // 飞机票也有行程
        assert!(keys(TicketType::Flight).contains(&"from"));
    }

    /// 提示词要跟着类型变（用户就是靠这个知道该填什么）
    #[test]
    fn placeholders_differ_per_type() {
        assert!(placeholder_of(TicketType::Meal, "code").contains("取餐码"));
        assert!(placeholder_of(TicketType::Package, "code").contains("取件码"));
        assert!(placeholder_of(TicketType::Movie, "code").contains("取票码"));
        assert!(placeholder_of(TicketType::Train, "code").contains("车次"));
        assert!(placeholder_of(TicketType::Flight, "code").contains("航班号"));
        assert!(placeholder_of(TicketType::Voucher, "code").contains("券码"));
        assert!(placeholder_of(TicketType::Music, "name").contains("演出"));
        assert!(placeholder_of(TicketType::Train, "from_time").contains("出发"));
    }

    /// 类型选择条只有七个类型，没有「自动」
    #[test]
    fn type_pills_have_no_auto_entry() {
        let mut found = 0;
        for t in TicketType::all() {
            assert!(!type_short(t).is_empty());
            found += 1;
        }
        assert_eq!(found, 7);
    }

    /// 编辑票券：录入卡要能按票种把字段回填出来
    #[test]
    fn edit_form_prefills_fields() {
        let pick = |v: &[(String, String)], k: &str| -> String {
            v.iter()
                .find(|(x, _)| x == k)
                .map(|(_, y)| y.clone())
                .unwrap_or_default()
        };

        // 取餐码：品牌 / 码
        let meal = Ticket {
            id: "1".into(),
            brand: "瑞幸".into(),
            code: "A128".into(),
            ty: TicketType::Meal,
            ..Default::default()
        };
        let v = form_values_for(&meal);
        assert_eq!(pick(&v, "brand"), "瑞幸");
        assert_eq!(pick(&v, "code"), "A128");

        // 火车票：行程字段一个都不能少
        let train = Ticket {
            id: "2".into(),
            code: "G13".into(),
            ty: TicketType::Train,
            travel: Some(crate::ticket::Travel {
                from: "北京南".into(),
                to: "上海虹桥".into(),
                from_time: "08:00".into(),
                to_time: "12:38".into(),
                date: "2026-12-05".into(),
                seat: "07车12A".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let v = form_values_for(&train);
        assert_eq!(pick(&v, "code"), "G13");
        assert_eq!(pick(&v, "from"), "北京南");
        assert_eq!(pick(&v, "to"), "上海虹桥");
        assert_eq!(pick(&v, "from_time"), "08:00");
        assert_eq!(pick(&v, "seat"), "07车12A");

        // 演唱会：二维码是链接时回填到 link
        let music = Ticket {
            id: "3".into(),
            name: "五月天".into(),
            code: "A3".into(),
            ty: TicketType::Music,
            qr: "https://m.damai.cn/x".into(),
            ..Default::default()
        };
        let v = form_values_for(&music);
        assert_eq!(pick(&v, "name"), "五月天");
        assert_eq!(pick(&v, "link"), "https://m.damai.cn/x");
    }
}
