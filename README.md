# 票灵阁推送器（AstroBox 插件）

把票夹里的**取餐码 / 取件码 / 电影票 / 火车票 / 飞机票 / 演出票 / 核销券**从电脑推送到
小米手环 Pro 上的「票灵阁」快应用（rpk 包名 `com.nailong.wallet`，工程在
`E:\Work\piaolingge\MI Band Pro`）。

- 手机 / 电脑侧：本插件（Rust → `wasm32-wasip2`，`.abp`）
- 手环侧：`MI Band Pro` 快应用，**本插件不改它一行代码**，只按它现有的
  `piaolingge.pickup` 协议对接
- 想实现的能力对齐 `E:\Work\NailongWallet`（Android 票夹 App）的**基础功能**：
  票夹、推送整表、手环回执、手环侧删除同步、演唱会封面下发
- 工程结构参照 `D:\mimoProject\AstroBoxPlugin`（Nexio 课程表推送器，同一个 AstroBox
  插件模板：`astrobox-ng-wit` 0.4 / `psys-world-v4` / api_level 4）

## 能做什么

| 功能 | 说明 |
| --- | --- |
| 票夹 | 插件页里维护票券：先选**类型**（七种，必选），字段与提示词随类型变；点一行展开「标记已使用 / 导入二维码 / 上传封面 / 删除」 |
| 卡券二维码 | 手环端用 `<qrcode value>` **自己渲染**二维码，插件只下发内容字符串。设了内容 `hasQr=true`，手环详情页就出二维码，否则退化成大字显示取餐码 |
| 二维码只靠导入 | 没有手打输入框。录入卡和票券面板都是「从图片导入二维码」：选一张截图，本地解出内容（移植 App 端 `QrPayloadDecoder`：整图 + 6 个候选区块、正相反相都试） |
| 演唱会封面 | 环上只有 `type=music` 的票会渲染封面；导入图片后压成目标尺寸 JPEG，按 `poster_request` 分片下发 |
| 大麦 / 秀动链接 | 演出表单里可粘链接：没单独导二维码时直接当二维码内容，手环扫码直达演出页（**只存档，不抓页面**） |
| 推送整表 | 一条 `action=replace` 把所有票发到手环（**必带 `revive`**）；票夹空时**什么都不发**，绝不拿空表去清手环 |
| 票夹同步 | 手环回传 `action=export` 的整表 → 插件票夹就变成「手环里现有的票」。手环来要数据而插件是空的时候（比如 AstroBox 刚重启），插件不推空表，改成反过来读手环 |
| 自动同步 | 每 60 秒自动向手环要一次票夹：手机 App 推到环上的票，会被自动收进插件票夹。可在页面上关掉 |
| 单向推送 | 在插件里加票 / 删除 / 标记已使用后，会立刻推给手环一次——环上的票夹是插件和 App 共同的真相，早推过去下一轮自动同步就不会把它抹掉 |
| 手环回执 | 收 `ack`，把「手环已接收 N 张」显示在状态卡（count 是手环过滤后**真正落表**的条数） |
| 手环索要 | 手环启动 / 重连时发 `action=request`，插件自动回推整表 |
| 删除同步 | 手环上左滑删掉的票，插件收到 `band_delete` 后同步移除并记墓碑，不再推回去 |
| 容量自适应 | 手环上报 `band_info.maxItems`，插件按它截断，页面提示超出多少张 |
| 封面分片 | 手环详情页发 `poster_request`，插件压图 → base64 → 1500 字符分片；缺片走 `poster_ack` 只补缺的几片 |
| 已使用标记 | 标记后手环不显示这张票（与 App 端 `HIDE_USED` 一致） |
| 自动同步 | 改完二维码 / 封面后自动重推一次，不用再手点 |

**没做**的部分：
- 高德导航帧转发（`navi_request` / `amap_island` 收到只记日志，不回包）。
- 通知自动识别 —— AstroBox 插件没有 `NotificationListenerService` 那类能力。
- **网络抓取**：宿主 `psys-host-v4` 没有 HTTP 客户端接口（只有 `websocket` / `browser` /
  `http-server`），所以「粘大麦链接自动解析演出名、日期、场馆、封面」这条路没做；
  按需求保持手动：链接只当存档/二维码内容，封面手动导入。

所以票券靠手动 / 剪贴板录入，二维码与封面一律从本地图片导入。

## 协议（与手环端 `src/common/store.js` 对齐）

```jsonc
// 插件 → 手环
{ "protocol": "piaolingge.pickup", "version": 1, "action": "replace",
  "items": [ … ], "revive": ["12", "13"] }        // revive：清掉手环上同 id 的删除墓碑
{ "protocol": "piaolingge.pickup", "version": 1, "action": "clear", "items": [] }
{ "protocol": "piaolingge.pickup", "version": 1, "action": "export",
  "reason": "astrobox-plugin", "sentAt": 1760000000000 }   // 要手环把票夹回传

// 手环 → 插件
{ "protocol", "type": "ack", "ok": true, "count": 3 }        // 整表收到
{ "protocol", "action": "request" }                          // 冷启动 / 重连索要整表
{ "protocol", "action": "band_delete", "id": "12" }          // 手环上删了这张
{ "protocol", "type": "band_info", "maxItems": 20 }          // 上报本机容量上限
{ "protocol", "type": "poster_request", "id": "12", "w": 432, "h": 692 }
{ "protocol", "type": "poster_ack", "id": "12", "missing": [3, 9] }
{ "protocol", "action": "export", "ok": true, "sentAt": 1760000000000,
  "items": [ … ] }                                            // 手环回传整表（rpk ≥ 1.0.1）
```

> `action=export` 是这套协议里**唯一需要 rpk 端配合**的扩展：手环 `store.js` 里加了
> `ACTION.EXPORT` 分支 + `exportAll(cb)`，把本地缓存的整表原样回传。手环 rpk 需要
> **≥ 1.0.1（versionCode 101）**；旧 rpk 收到 export 会当未知 action 忽略（插件侧只会等到超时）。

单条票券（与 App 端 `WearableBandSync.buildPayloadWithCount` 同一形状）：

```jsonc
{ "id": "12", "brand": "瑞幸", "name": "瑞幸咖啡", "goods": "生椰拿铁",
  "when": "", "info": "", "type": "meal", "code": "A128",
  "used": false, "hasQr": false, "qr": "",
  "travel": { "from": "", "to": "", "fromTime": "", "toTime": "",
              "duration": "", "date": "", "price": "", "seat": "" } }
```

`type` 必须是手环白名单里的 `music / movie / train / flight / voucher / meal / package`；
`code` 与 `brand` 全空的行手环会丢弃，插件在推送前就过滤掉了。

### 封面（海报）分片

```jsonc
// 插件 → 手环，一片一条
{ "protocol", "type": "poster", "id": "12", "ok": true,
  "seq": 0, "total": 42, "len": 62134, "data": "<最多 1500 字符 base64>" }
// 这张票没有封面
{ "protocol", "type": "poster", "id": "12", "ok": false }
```

- 目标尺寸：手环报的 `w` 落在 200~600 就用它，超过按 600，没报用 480 宽；
  高同理（200~2400），没报则宽 × 1.6
- 处理链：cover 缩放 → 居中裁切 → 烤入遮罩渐变（上 `#3E3E3E`(α242) → 27% 处透明 →
  63.5% 起纯黑）→ JPEG q85 → base64 → 1500 字符分片
- 分片间隔 30ms（用宿主定时器排队，不阻塞事件循环，也不压满 BLE 队列）
- 手环端限制 `total ≤ 512`，即单张封面 base64 不超过约 768KB（本插件压完通常几十 KB）

## 使用

1. AstroBox 里连上手环，手环上装好「票灵阁」rpk
2. 安装 `dist/票灵阁推送器.abp`
3. 打开插件页：
   - 「手环」卡选目标设备（没连接时点「刷新」）
   - 「录入」卡先选**类型**（默认取餐码，没有"自动"这一档），字段和提示词会跟着变
     （取餐码只要商家+码，火车票要车次/出发/到达/日期/座位/时刻）。填完点「添加」，
     输入框自动清空并保持展开，类型也保留，可以连着录同类票
   - 二维码：「从图片导入二维码」选一张截图；演唱会封面同理「导入封面图片」；
     演出票还可以粘「大麦 / 秀动链接」，没单独导二维码时直接当二维码内容
   - 或「从剪贴板添加」：自动从一段订单文字里挑出码（这条路径的类型仍按关键词猜）
   - 点「推送到手环」
4. 手环上打开「票灵阁」查看；之后每次打开应用它都会自己向插件要一次数据
5. 票夹里点某一行可以「导入二维码 / 上传封面 / 标记已使用 / 删除」，改完自动重推

> 票夹只活在插件内存里（AstroBox 插件没有持久化存储接口），AstroBox 重启后清空。
> 界面上的 JSON 导入 / 导出入口先按需求去掉了，`Ticket::to_store_json` / `from_json`
> 和 `sample-tickets.json` 都还在，以后要接回来直接加按钮即可。

### 自动同步（和手机 App 一起用）

插件读不到 App 的数据，但两边都能跟手环说话，所以用**手环当共同真相**：

```
App  ──replace──▶  手环「票灵阁」  ◀──export（每 60 秒）──  插件
插件 ──replace──▶        │
```

- 每 60 秒插件发一次 `action=export`，手环把当前票夹回传 → 插件票夹被更新
  （封面是本机文件，按 id 保留）；页面「推送」区能看到「自动同步：开 · 上次：刚刚」
- **打开页面时也会立刻要一次**（手环可能已经被 App 改过）；**切换目标手环**时会清掉旧数据再拉一次
- 插件里加票 / 删除 / 标记已使用时**立刻推给手环**，这样下一轮同步不会把它按旧状态盖回来
- 本地还没推上去的新票不会被一次同步抹掉：回传里没有的 id 会保留，并提示「另有 N 张本地新票还没推送」
- 想彻底手动的话，页面上点「关闭自动同步」即可（定时器还在，只是不发请求）
- 前提：手环上的「票灵阁」在运行，通道才通；不在前台时这轮静默跳过，5 秒后放开重试

### 多台手环

插件票夹永远只对应「手环」卡里打 ✓ 的那一台：

- 推送、清空、自动同步、手环来 `request` 时回推，全都只作用于这台
- 其它设备发来的 `request` / `export` 直接忽略并记日志——避免把 A 的票推给 B
- 换设备（或原来那台掉线、自动改选第一台）会清空插件票夹并重新拉一次新的

## 构建

```bash
rustup target add wasm32-wasip2     # 需要 Rust + Python 3
python scripts/build_dist.py --release --package
```

产物在 `dist/`：`manifest.json`、`piaolingge_band_sync.wasm`、`icon.png`，以及可直接
安装的 `票灵阁推送器.abp`（只出一个包）。

> `clipboard` 做成了 cargo feature（默认开）。若某版 AstroBox 的 v4 链接器不提供
> `astrobox:psys-host-v4/clipboard`，可以用 `--no-default-features` 构建，
> 「从剪贴板添加」会退化成提示改用输入框粘贴。

单元测试（票券解析 / 协议信封 / 封面编码，走宿主 target）：

```bash
cargo test --target x86_64-pc-windows-gnu
```

## 目录结构

```
Cargo.toml              # 依赖 astrobox-ng-wit 0.4 + image 0.25（只开 jpeg/png）
manifest.json           # 插件清单（api_level 4，entry = piaolingge_band_sync.wasm）
.cargo/config.toml      # 默认 target = wasm32-wasip2
scripts/build_dist.py   # 构建打包脚本（修过 Windows GBK 解码）
src/lib.rs              # 入口：lifecycle + event_v3（on_event / on_ui_event / on_ui_render）
src/ui.rs               # 插件页面与按钮流程（ui_v3 Builder API）
src/push.rs             # 设备发现、接收注册、整表推送、上行消息分发
src/poster.rs           # 封面压图（cover + 渐变遮罩 + JPEG q85）与分片下发
src/qr.rs               # 从截图里解二维码（整图 + 6 个候选区块、正相反相）
src/ticket.rs           # 票券模型、录入解析、手环 item 组装
src/state.rs            # 全局状态（票夹、设备、容量、墓碑、封面缓存）
sample-tickets.json     # 可直接导入的票夹示例
```

## 排错记录

- **票推过去「闪一下就没了」**：手环端给「用户在环上删过的票」记墓碑（`tombstones`，
  保留 14 天），`replace` 时按 **id** 过滤；只有 payload 里 `revive: [id]` 才会先删墓碑再落表。
  之前插件 id 每次重启都从 1 开始，新票正好撞上旧墓碑：第一包渲染出来、第二包（墓碑读完盘）
  就把它滤掉 → 表现就是闪一下消失。现在两手都做了：
  1. 每次 `replace` 都带 `revive: [全部 id]`（插件就是唯一事实来源）；
  2. id 从时间派生（`100000 + now_ms() % 900000`），跨重启不重复。
- **输入框别传 `value`**：给 `INPUT` 元素塞 `value` 就成了受控组件，任何一次重渲染
  （比如 15 秒的设备刷新）都会把刚敲的字冲回旧值，表现是「输不进去 / 打字不显示」。
  现在输入框不传 `value`，文字由元素自己持有，靠 `Input` 事件回写到 state；
  需要清空时把 `key` 换个值（`form_key`）让元素重新挂载。
- **空闲时别重渲染**：`refresh_devices` 每 15 秒跑一次，设备列表没变化就不 render，
  否则一直重建整棵树会明显发卡。
- **不要用 `show_dialog`**：宿主只实现了部分 dialog 组合。`DialogType::Input` +
  `DialogStyle::System` 会直接返回默认结果（日志：
  `dialog::show_dialog receive an unimplemented combination ... and return the default
  result`），表现就是「点了没反应」。所以录入与票券操作全部改成页面内实现：
  输入用 `INPUT` 元素 + `Input` 事件（前端传 `{"type":"input","value":"…"}`），
  票券操作用行内展开面板；只有 `pick_file` / `save_file_*` 这类文件对话框交给宿主。
- **输入框事件里不要重渲染**：`Input` 事件只更新 state，一渲染输入框就重建，焦点和光标全丢。
- **「插件安装失败」（安装后必看第一条）**：AstroBox 前端对安装失败只显示
  `plugin.install.failed` 这句通用文案（后端返回的是字符串时 `e instanceof Error`
  为假，真实原因被吞掉），而 `plugsys_install_abp` 失败不写日志，所以只能靠对比
  已经装上的插件来定位。已知的硬性要求：
  - `manifest.json` 的字段要齐。已安装的 6 个插件**全部**带 `website`（可以是空串），
    缺字段会导致清单反序列化失败 → 安装失败。本插件曾经漏掉 `website`，已补上。
  - `permissions` 只写已知会被识别的名字（`device` / `interconnect` /
    `register_interconnect_recv` 等）；随手加 `clipboard` 这种没见过的名字有被拒风险。
  - 插件包（.abp）就是 zip，根目录放 `manifest.json` + `entry` 指定的 wasm + `icon`，
    和能装上的插件结构完全一致。
- **clipboard 导入**：宿主二进制里确实实现了 `astrobox:psys-host-v4/clipboard`
  （`pluginsystem::v4::host::clipboard`），但旧版本可能只在宿主侧定义、链接器没挂上。
  所以 `clipboard` 做成了 cargo feature（默认开），`--no-default-features` 构建出来的
  变体「从剪贴板添加」自动退化成「粘贴文本添加」（输入框里粘贴）。
- **同一个 target 目录来回切 feature 会拿到旧产物**：`cargo build --release` 在
  `--no-default-features` 之后可能直接 "Finished in 0.19s" 不重建，导致两份产物混在一起。
  现在只出主线包（不再切 feature 构建），打包后可用
  `wasm-tools component wit dist/piaolingge_band_sync.wasm` 核对导入集合。
- **手环消息收不到 / 界面没反应**：先确认为哪些设备注册了 `register_interconnect_recv`
  （插件加载时注册一次，页面渲染与推送时补注册，另有 15s 定时刷新）。
- **上行消息形态**：手环发 `connect.send({ data: body })`，桥接层会把参数整体序列化，
  插件拿到的是 `{"data":{…}}` 或 `{"data":"{…}"}`；实机上还见过宿主把二进制载荷
  hex 化放在 `payloadHex` 里。`push::unwrap_message` 三条路一起走（信封逐层剥 ≤ 4 层、
  hex 解码、都不行就记日志）。
- **api_level 4**：AstroBox 对 api_level 2/3 用旧 wasmtime，而当前 rustc 给
  `wasm32-wasip2` 发的是 `wasi:*@0.2.12` 导入，只有新运行时能给，所以必须 api_level 4 +
  `astrobox-ng-wit` 0.4（与官方 V4 插件同构）。`wasm-tools component wit` 可核对。
- **`tracing-appender` 必须锁 0.2.3**：0.2.5 在 `wasm32-wasip2` 上编译不过。
- **打包脚本在 Windows 崩 `UnicodeDecodeError`**：`cargo metadata` 输出按 GBK 解码会炸，
  已改成 `encoding="utf-8", errors="replace"`。
- **别在持锁时再取锁**：`state::lock()` 用的是普通 `std::sync::Mutex`，不可重入；
  所有 `push_status = outcome.message()` 这类写法都保证 RHS 在锁外算完。
