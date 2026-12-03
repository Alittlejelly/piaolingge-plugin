use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use crate::ticket::{Ticket, TicketType};

/// 手环端 store.js 的 ITEMS_DEFAULT：手环会用 band_info 上报真实上限，这里只是兜底
pub const BAND_MAX_ITEMS_DEFAULT: usize = 20;
/// 与 App 端 MAX_ITEMS 一致的上限，防止手环上报一个离谱的值
pub const BAND_MAX_ITEMS_CAP: usize = 200;
/// 封面 base64 缓存张数：够覆盖同时查看的几张票，又不至于把内存吃穿
pub const POSTER_CACHE_MAX: usize = 4;

/// 一次封面分片下发任务（手环一次只开一条缓冲区，同一时刻只跑一个）
pub struct PosterJob {
    pub id: String,
    pub addr: String,
    pub b64: std::sync::Arc<String>,
    pub total: usize,
    pub pending: VecDeque<usize>,
    pub timer: Option<u64>,
}

/// 一次性状态：本插件只维护「当前票夹 + 当前手环」
pub struct AppState {
    pub root_element_id: Option<String>,

    // ── 票夹 ──
    pub tickets: Vec<Ticket>,
    /// 自增 id 计数器（与 App 端一致：id 就是数字字符串）
    pub next_seq: u64,

    // ── 手环 ──
    pub devices: Vec<(String, String)>,
    pub selected_addr: Option<String>,
    pub registered_devices: Vec<String>,
    pub device_timer_started: bool,
    /// 手环上报的容量上限（band_info.maxItems）
    pub band_max_items: usize,
    /// 手环上被删掉的票 id：之后不再下发（与 App 端的墓碑一致）
    pub band_deleted: Vec<String>,
    /// 最近一次 ack 的条数
    pub last_ack: Option<usize>,

    // ── 封面 ──
    /// id → base64（LRU，最多 POSTER_CACHE_MAX 条），手环补片时直接切出来重发
    pub poster_cache: Vec<(String, String)>,
    pub poster_job: Option<PosterJob>,

    // ── 文案 ──
    pub status: String,
    pub push_status: String,
    pub band_status: String,
    pub poster_status: String,

    // ── 页面内交互状态 ──
    /// 录入表单是否展开
    pub form_open: bool,
    /// 表单开着时收到了手环消息 / 设备变动：先记下来，等用户不再编辑再重渲染。
    /// （宿主重渲染会把输入框里的字冲掉，所以编辑期间绝不能重画。）
    pub pending_rerender: bool,
    /// 推送后等手环回执的令牌与定时器
    pub ack_token: u64,
    pub ack_waiting: bool,
    pub ack_timer: Option<u64>,
    /// 自动同步：定期向手环要一次票夹（手机 App 推到表上的票就会自动收进来）
    pub poll_enabled: bool,
    /// 已经在等上一次导出的回包，别叠加请求
    pub sync_waiting: bool,
    pub sync_timer: Option<u64>,
    /// 上次同步成功的时间（毫秒）
    pub last_sync_ms: u64,
    /// 录入表单的字段值（key 与 ui::fields_for 里的字段一一对应）。
    /// 用 key-value 而不是固定几个字段：不同类型的票要填的东西不一样
    /// （取餐码只要商家+码，火车票要出发/到达/时刻/座位）。
    pub form_values: Vec<(String, String)>,
    /// 当前选的类型（必选，默认取餐码）
    pub form_type: TicketType,
    /// 输入框的重建计数：加完一张票后 +1，让输入框以新 key 重新挂载（从而清空）
    pub form_key: u64,
    /// 录入卡里已经导入好的封面图（只有演唱会票用得上）
    pub form_poster: Option<Vec<u8>>,
    pub form_poster_name: String,
    /// 当前展开操作面板的票券下标
    pub open_ticket: Option<usize>,
    /// 正在编辑哪张票（None = 录入新票）。编辑时录入卡会预填它的字段
    pub edit_index: Option<usize>,
}

static STATE: OnceLock<Mutex<AppState>> = OnceLock::new();

pub fn state() -> &'static Mutex<AppState> {
    STATE.get_or_init(|| {
        Mutex::new(AppState {
            root_element_id: None,
            tickets: Vec::new(),
            // 从时间派生一个起始序号：插件每次重启 next_seq 都从 1 开始的话，
            // 新票的 id 会撞上手环里旧票的墓碑（手环按 id 记 14 天），导致票发过去不显示。
            next_seq: 100_000 + now_ms() % 900_000,
            devices: Vec::new(),
            selected_addr: None,
            registered_devices: Vec::new(),
            device_timer_started: false,
            band_max_items: BAND_MAX_ITEMS_DEFAULT,
            band_deleted: Vec::new(),
            last_ack: None,
            poster_cache: Vec::new(),
            poster_job: None,
            status: "还没有票券：点下面「手动添加」或「从剪贴板添加」".into(),
            push_status: String::new(),
            band_status: String::new(),
            poster_status: String::new(),
            form_open: false,
            pending_rerender: false,
            ack_token: 0,
            ack_waiting: false,
            ack_timer: None,
            poll_enabled: true,
            sync_waiting: false,
            sync_timer: None,
            last_sync_ms: 0,
            form_values: Vec::new(),
            form_type: TicketType::Meal,
            form_key: 0,
            form_poster: None,
            form_poster_name: String::new(),
            open_ticket: None,
            edit_index: None,
        })
    })
}

/// 拿锁的小工具：中毒了也继续用（插件里没有比「界面卡死」更糟的结果）
pub fn lock() -> std::sync::MutexGuard<'static, AppState> {
    state().lock().unwrap_or_else(|p| p.into_inner())
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl AppState {
    /// 写录入表单里某个字段
    pub fn form_set(&mut self, key: &str, value: String) {
        if let Some(slot) = self.form_values.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        } else {
            self.form_values.push((key.to_string(), value));
        }
    }

    pub fn form_clear(&mut self) {
        self.form_values.clear();
    }

    /// 给新票分配一个没被占用的 id
    pub fn alloc_id(&mut self) -> String {
        loop {
            let id = self.next_seq.to_string();
            self.next_seq += 1;
            if !self.tickets.iter().any(|t| t.id == id) {
                return id;
            }
        }
    }

    /// 追加一批票（新票放最前面，手环列表也是这个顺序）
    pub fn add_tickets(&mut self, mut rows: Vec<Ticket>) {
        for t in rows.iter_mut() {
            if t.id.trim().is_empty() {
                t.id = self.alloc_id();
            } else {
                // 导入的 id 可能与已有票撞车：换成新的，别把两张票揉成一张
                if self.tickets.iter().any(|x| x.id == t.id) {
                    t.id = self.alloc_id();
                }
                if let Ok(n) = t.id.parse::<u64>() {
                    if n >= self.next_seq {
                        self.next_seq = n + 1;
                    }
                }
            }
            if t.at == 0 {
                t.at = now_ms();
            }
        }
        // 新的排前面
        let mut merged = rows;
        merged.append(&mut self.tickets);
        self.tickets = merged;
    }

    pub fn remove_ticket_at(&mut self, idx: usize) -> Option<Ticket> {
        if idx < self.tickets.len() {
            Some(self.tickets.remove(idx))
        } else {
            None
        }
    }

    pub fn ticket_index(&self, id: &str) -> Option<usize> {
        self.tickets.iter().position(|t| t.id == id)
    }

    /// 手环删掉的票：记墓碑并就地删掉（票在插件里也没了，与 App 端同理）
    pub fn mark_band_deleted(&mut self, id: &str) {
        if !self.band_deleted.iter().any(|x| x == id) {
            self.band_deleted.push(id.to_string());
        }
    }

    /// 能推给手环的票（跳过墓碑，跳过手环会丢弃的空行）
    pub fn pushable(&self) -> Vec<&Ticket> {
        self.tickets
            .iter()
            .filter(|t| t.syncable() && !self.band_deleted.iter().any(|d| d == &t.id))
            .collect()
    }

    /// 手环容量上限（band_info 上报值，夹在 [1, CAP]）
    pub fn cap(&self) -> usize {
        self.band_max_items.clamp(1, BAND_MAX_ITEMS_CAP)
    }

    pub fn put_poster_cache(&mut self, id: &str, b64: String) {
        self.poster_cache.retain(|(k, _)| k != id);
        self.poster_cache.push((id.to_string(), b64));
        while self.poster_cache.len() > POSTER_CACHE_MAX {
            self.poster_cache.remove(0);
        }
    }

    pub fn get_poster_cache(&self, id: &str) -> Option<&String> {
        self.poster_cache
            .iter()
            .find(|(k, _)| k == id)
            .map(|(_, v)| v)
    }
}
