//! 票券数据模型：与手环端 `src/common/store.js` 的 normalize() 对齐。
//!
//! 手机端（NailongWallet `WearableBandSync.buildPayloadWithCount`）下发的单条票券形状：
//!
//! ```jsonc
//! { "id": "12", "brand": "瑞幸", "name": "瑞幸咖啡", "goods": "生椰拿铁",
//!   "when": "", "info": "", "type": "meal", "code": "A128",
//!   "used": false, "hasQr": true, "qr": "A128",
//!   "travel": { "from": "", "to": "", "fromTime": "", "toTime": "",
//!               "duration": "", "date": "", "price": "", "seat": "" } }
//! ```
//!
//! 手环端只认 `TYPES` 白名单里的 type，且 `code` 与 `brand` 全空的行会被丢掉
//! （store.js: `if (!code && !brand) return null`），这里在推送前就按同样的规则过滤。

use serde_json::{json, Map, Value};

/// 手环端 store.js 的 TYPES 白名单（顺序与手环分类栏一致）
pub const BAND_TYPES: [&str; 7] = ["music", "movie", "train", "flight", "voucher", "meal", "package"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TicketType {
    /// 演出现场
    Music,
    /// 电影票
    Movie,
    /// 火车票
    Train,
    /// 飞机票
    Flight,
    /// 核销券
    Voucher,
    /// 取餐码
    #[default]
    Meal,
    /// 取件码
    Package,
}

impl TicketType {
    pub fn band_key(self) -> &'static str {
        match self {
            Self::Music => "music",
            Self::Movie => "movie",
            Self::Train => "train",
            Self::Flight => "flight",
            Self::Voucher => "voucher",
            Self::Meal => "meal",
            Self::Package => "package",
        }
    }

    /// 与手环分类栏一致的中文名
    pub fn label(self) -> &'static str {
        match self {
            Self::Music => "演出现场",
            Self::Movie => "电影票",
            Self::Train => "火车票",
            Self::Flight => "飞机票",
            Self::Voucher => "核销券",
            Self::Meal => "取餐码",
            Self::Package => "取件码",
        }
    }

    /// 接受英文 key、手环中文名，以及用户可能顺手写的同义词
    pub fn parse(raw: &str) -> Option<Self> {
        let t = raw.trim().to_ascii_lowercase();
        if t.is_empty() {
            return None;
        }
        if let Some(i) = BAND_TYPES.iter().position(|k| *k == t) {
            return Some(Self::all()[i]);
        }
        let by_label = match raw.trim() {
            "演出现场" | "演出" | "演唱会" | "音乐" => Some(Self::Music),
            "电影票" | "电影" => Some(Self::Movie),
            "火车票" | "火车" | "高铁" => Some(Self::Train),
            "飞机票" | "航班" | "机票" | "飞机" => Some(Self::Flight),
            "核销券" | "券" | "优惠券" | "核销" => Some(Self::Voucher),
            "取餐码" | "取餐" | "餐" => Some(Self::Meal),
            "取件码" | "取件" | "快递" | "包裹" => Some(Self::Package),
            _ => None,
        };
        by_label
    }

    pub fn all() -> [Self; 7] {
        [
            Self::Music,
            Self::Movie,
            Self::Train,
            Self::Flight,
            Self::Voucher,
            Self::Meal,
            Self::Package,
        ]
    }

    /// 没有显式指定类型时按文字猜：猜不中按取餐码处理（最常见的用法）
    pub fn infer(text: &str) -> Self {
        if let Some(t) = Self::parse(text) {
            return t;
        }
        let hay = text;
        let has = |keys: &[&str]| keys.iter().any(|k| hay.contains(k));
        if has(&["演唱会", "演出", "大麦", "live", "LIVE", "音乐节"]) {
            Self::Music
        } else if has(&["电影", "影城", "观影", "万达", "CGV"]) {
            Self::Movie
        } else if has(&["火车", "高铁", "动车", "铁路", "G1234", "车次"]) {
            Self::Train
        } else if has(&["航班", "机票", "飞机", "值机"]) {
            Self::Flight
        } else if has(&["取件", "快递", "驿站", "取货", "丰巢", "寄存", "包裹", "顺丰", "菜鸟"]) {
            Self::Package
        } else if has(&["券", "核销", "核验", "团购", "餐券"]) {
            Self::Voucher
        } else {
            Self::Meal
        }
    }
}

/// 火车 / 飞机行程卡字段（手环详情页 `travel` 对象）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Travel {
    pub from: String,
    pub to: String,
    pub from_time: String,
    pub to_time: String,
    pub duration: String,
    pub date: String,
    pub price: String,
    pub seat: String,
}

impl Travel {
    pub fn is_empty(&self) -> bool {
        self.from.is_empty()
            && self.to.is_empty()
            && self.from_time.is_empty()
            && self.to_time.is_empty()
            && self.duration.is_empty()
            && self.date.is_empty()
            && self.price.is_empty()
            && self.seat.is_empty()
    }

    fn to_json(&self) -> Value {
        json!({
            "from": self.from,
            "to": self.to,
            "fromTime": self.from_time,
            "toTime": self.to_time,
            "duration": self.duration,
            "date": self.date,
            "price": self.price,
            "seat": self.seat,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Ticket {
    pub id: String,
    pub brand: String,
    pub name: String,
    /// 餐品名（手环首页第三行）
    pub goods: String,
    /// 演唱会的「日期 + 开场时间」
    pub when: String,
    /// 演唱会的「场馆 / 座位 / 票价」
    pub info: String,
    pub ty: TicketType,
    pub code: String,
    pub used: bool,
    /// 二维码内容（与取餐码分开：只有真实的 qrPayload 才下发，手环据此决定显不显示「查看二维码」）
    pub qr: String,
    pub travel: Option<Travel>,
    /// 封面原图字节（用户在本插件里导入，只在插件内存里，不参与整表 JSON）
    pub poster: Option<Vec<u8>>,
    pub poster_name: String,
    pub at: u64,
}

impl Ticket {
    /// 手环列表上显示的主标题：name → brand → 类型名
    pub fn display_name(&self) -> String {
        let n = self.name.trim();
        if !n.is_empty() {
            return n.to_string();
        }
        let b = self.brand.trim();
        if !b.is_empty() {
            return b.to_string();
        }
        self.ty.label().to_string()
    }

    pub fn has_qr(&self) -> bool {
        !self.qr.trim().is_empty()
    }

    pub fn has_poster(&self) -> bool {
        self.poster.as_ref().map(|p| !p.is_empty()).unwrap_or(false)
    }

    /// 能不能推给手环：手环端会丢弃 code 与 brand 都为空的行
    pub fn syncable(&self) -> bool {
        !self.code.trim().is_empty() || !self.brand.trim().is_empty()
    }

    /// 转成手环端能直接吃下的单条票券
    pub fn to_band_item(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("id".into(), json!(self.id));
        obj.insert("brand".into(), json!(self.brand));
        obj.insert("name".into(), json!(self.display_name()));
        // 餐品名与商家名重复就不发，省一趟流量（与 App 端一致）
        let skip_goods = self.goods == self.name || self.goods == self.brand;
        obj.insert(
            "goods".into(),
            json!(if skip_goods { "" } else { self.goods.as_str() }),
        );
        obj.insert("when".into(), json!(self.when));
        obj.insert("info".into(), json!(self.info));
        obj.insert("type".into(), json!(self.ty.band_key()));
        obj.insert("code".into(), json!(self.code));
        obj.insert("used".into(), json!(self.used));
        obj.insert("hasQr".into(), json!(self.has_qr()));
        obj.insert("qr".into(), json!(if self.has_qr() { self.qr.as_str() } else { "" }));
        if let Some(t) = &self.travel {
            if !t.is_empty() {
                obj.insert("travel".into(), t.to_json());
            }
        }
        obj.insert("at".into(), json!(self.at));
        Value::Object(obj)
    }

    /// 导出成票夹文件（额外带上 posterBase64，方便换机器 / 重启后恢复）。
    /// 界面上的导入/导出入口暂时去掉了，这两个方法留着，接回来直接能用。
    #[allow(dead_code)]
    pub fn to_store_json(&self) -> Value {
        let mut v = self.to_band_item();
        if let (Value::Object(obj), Some(bytes)) = (&mut v, &self.poster) {
            if !bytes.is_empty() {
                use base64::Engine;
                obj.insert(
                    "posterBase64".into(),
                    json!(base64::engine::general_purpose::STANDARD.encode(bytes)),
                );
                obj.insert("posterName".into(), json!(self.poster_name));
            }
        }
        v
    }

    /// 从手环同一个形状的 JSON 解析（导入文件用；字段尽量宽容）
    #[allow(dead_code)]
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let get = |k: &str| -> String {
            v.get(k)
                .map(|x| match x {
                    Value::String(s) => s.trim().to_string(),
                    Value::Null => String::new(),
                    other => other.to_string().trim_matches('"').to_string(),
                })
                .unwrap_or_default()
        };

        let code = get("code");
        let brand = get("brand");
        if code.is_empty() && brand.is_empty() {
            return Err("缺少 code / brand".into());
        }
        let name = get("name");
        let ty = TicketType::parse(&get("type"))
            .or_else(|| {
                let kind = get("kind").to_ascii_lowercase();
                match kind.as_str() {
                    "express" | "locker" => Some(TicketType::Package),
                    "drink" | "fastfood" | "meal" => Some(TicketType::Meal),
                    _ => None,
                }
            })
            .unwrap_or_else(|| TicketType::infer(&format!("{brand} {name} {code}")));

        let used = v
            .get("used")
            .map(|u| match u {
                Value::Bool(b) => *b,
                Value::Number(n) => n.as_i64().unwrap_or(0) == 1,
                Value::String(s) => s == "true" || s == "1",
                _ => false,
            })
            .unwrap_or(false);

        let travel = v.get("travel").and_then(|t| {
            let s = |k: &str| {
                t.get(k)
                    .map(|x| x.as_str().unwrap_or_default().trim().to_string())
                    .unwrap_or_default()
            };
            let tr = Travel {
                from: s("from"),
                to: s("to"),
                from_time: s("fromTime"),
                to_time: s("toTime"),
                duration: s("duration"),
                date: s("date"),
                price: s("price"),
                seat: s("seat"),
            };
            if tr.is_empty() {
                None
            } else {
                Some(tr)
            }
        });

        let poster = v
            .get("posterBase64")
            .and_then(Value::as_str)
            .and_then(|b64| {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()
            });

        Ok(Self {
            id: get("id"),
            brand,
            name,
            goods: get("goods"),
            when: get("when"),
            info: get("info"),
            ty,
            code,
            used,
            qr: get("qr"),
            travel,
            poster,
            poster_name: get("posterName"),
            at: v.get("at").and_then(Value::as_u64).unwrap_or(0),
        })
    }
}

/// 把用户在一行里填的内容解析成票券（剪贴板路径用；界面上的三个输入框走 Ticket 直构）。
///
/// 支持（`|` 与全角 `｜` 都行）：
/// - `A128`                  只要码
/// - `瑞幸|A128`             品牌 + 码
/// - `瑞幸|生椰拿铁|A128`     品牌 + 品名 + 码
/// - `瑞幸|生椰拿铁|A128|meal` 再显式指定类型
/// 多行输入 = 多张票，一行一张。
#[allow(dead_code)]
pub fn parse_manual_input(text: &str, seq_base: u64) -> Result<Vec<Ticket>, String> {
    let mut out = Vec::new();
    let mut seq = seq_base;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line
            .split(['|', '｜', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            continue;
        }
        let (brand, goods_or_name, code, ty) = match parts.len() {
            1 => (
                String::new(),
                String::new(),
                parts[0].to_string(),
                TicketType::infer(parts[0]),
            ),
            2 => (
                parts[0].to_string(),
                String::new(),
                parts[1].to_string(),
                TicketType::infer(&format!("{} {}", parts[0], parts[1])),
            ),
            3 => (
                parts[0].to_string(),
                parts[1].to_string(),
                parts[2].to_string(),
                TicketType::infer(&format!("{} {} {}", parts[0], parts[1], parts[2])),
            ),
            _ => (
                parts[0].to_string(),
                parts[1].to_string(),
                parts[2].to_string(),
                TicketType::parse(parts[3]).unwrap_or_else(|| {
                    TicketType::infer(&format!("{} {} {}", parts[0], parts[1], parts[2]))
                }),
            ),
        };
        if code.is_empty() {
            return Err("每条票券都至少要有一个码".into());
        }
        out.push(Ticket {
            id: seq.to_string(),
            brand,
            name: goods_or_name.clone(),
            goods: String::new(),
            when: String::new(),
            info: String::new(),
            ty,
            code,
            used: false,
            qr: String::new(),
            travel: None,
            poster: None,
            poster_name: String::new(),
            at: 0,
        });
        seq += 1;
    }
    if out.is_empty() {
        return Err("没有识别到任何内容".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_code_line() {
        let t = parse_manual_input("A128", 1).expect("parse");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].code, "A128");
        assert_eq!(t[0].ty, TicketType::Meal);
    }

    #[test]
    fn brand_and_code() {
        let t = parse_manual_input("瑞幸｜A128", 1).expect("parse");
        assert_eq!(t[0].brand, "瑞幸");
        assert_eq!(t[0].code, "A128");
        assert_eq!(t[0].display_name(), "瑞幸");
    }

    #[test]
    fn keyword_inference() {
        assert_eq!(
            parse_manual_input("顺丰|123456789012", 1).unwrap()[0].ty,
            TicketType::Package
        );
        assert_eq!(
            parse_manual_input("万达影城|654321", 1).unwrap()[0].ty,
            TicketType::Movie
        );
    }

    #[test]
    fn explicit_type_wins() {
        let t = parse_manual_input("大麦|演唱会票|8899|music", 1).expect("parse");
        assert_eq!(t[0].ty, TicketType::Music);
    }

    #[test]
    fn multi_line_makes_many() {
        let t = parse_manual_input("瑞幸|A128\n肯德基|7788\n", 7).expect("parse");
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].id, "7");
        assert_eq!(t[1].id, "8");
    }

    #[test]
    fn band_item_matches_band_schema() {
        let mut t = parse_manual_input("瑞幸|生椰拿铁|A128|meal", 3).expect("parse");
        t[0].qr = "https://x/1".into();
        let v = t[0].to_band_item();
        assert_eq!(v["id"], "3");
        assert_eq!(v["type"], "meal");
        assert_eq!(v["hasQr"], true);
        assert_eq!(v["qr"], "https://x/1");
        assert_eq!(v["used"], false);
        // 品名与 name 相同 → goods 置空
        assert_eq!(v["goods"], "");
    }

    #[test]
    fn import_used_accepts_loose_types() {
        let v = json!({"code": "A1", "brand": "KFC", "used": 1, "type": "MEAL"});
        let t = Ticket::from_json(&v).expect("import");
        assert!(t.used);
        assert_eq!(t.ty, TicketType::Meal);
    }

    #[test]
    fn import_rejects_empty_row() {
        let v = json!({"goods": "x"});
        assert!(Ticket::from_json(&v).is_err());
    }

    /// 二维码内容下发：hasQr 跟着内容走，手环据此决定渲不渲染 <qrcode>
    #[test]
    fn qr_payload_marks_has_qr() {
        let t = Ticket {
            id: "1".into(),
            code: "A128".into(),
            qr: "https://m.damai.cn/t?code=XYZ".into(),
            ..Default::default()
        };
        let v = t.to_band_item();
        assert_eq!(v["hasQr"], true);
        assert_eq!(v["qr"], "https://m.damai.cn/t?code=XYZ");

        let empty = Ticket {
            id: "2".into(),
            code: "A128".into(),
            ..Default::default()
        };
        let v = empty.to_band_item();
        assert_eq!(v["hasQr"], false);
        assert_eq!(v["qr"], "");
    }

    /// 封面只对 type=music 生效（手环 detail 页只有演唱会版式渲染封面）
    #[test]
    fn music_type_is_what_gets_a_cover() {
        assert_eq!(TicketType::Music.band_key(), "music");
        assert_eq!(TicketType::infer("大麦 五月天 演唱会 A3"), TicketType::Music);
    }

    #[test]
    fn travel_roundtrip() {
        let v = json!({
            "code": "G1234", "brand": "", "name": "北京南 → 上海虹桥", "type": "train",
            "travel": {"from": "北京南", "to": "上海虹桥", "fromTime": "08:00", "seat": "07车12A"}
        });
        let t = Ticket::from_json(&v).expect("import");
        let out = t.to_band_item();
        assert_eq!(out["travel"]["from"], "北京南");
        assert_eq!(out["travel"]["seat"], "07车12A");
    }

    /// 仓库里的 sample-tickets.json 必须能被导入流程完整吃下
    #[test]
    fn sample_file_imports() {
        let text = include_str!("../sample-tickets.json");
        let v: Value = serde_json::from_str(text).expect("sample json");
        let items = v["items"].as_array().expect("items");
        assert_eq!(items.len(), 5);
        for item in items {
            let t = Ticket::from_json(item).expect("sample ticket");
            assert!(t.syncable(), "{} 应该能推给手环", t.code);
            // 手环端只认白名单 type
            assert!(BAND_TYPES.contains(&t.ty.band_key()));
        }
    }
}
