//! 美股／台股公開數據分析 GUI (v0.6.2)
//! - 美股／台股分頁；熱門股下拉選單；可自填代號
//! - 可選分析時段、Yahoo 公開數據擷取、技術指標計算與圖表
//! - 圖表 X 軸年月日；滑鼠懸停顯示該日股價／成交量（資料改為左上方顯示）
//! - 趨勢圖表新增台灣慣用紅漲綠跌 K 線圖
//! - 專業面分析（長期投資者視角 + 波動率部位建議 + 市場別提醒）
//! - 定期定額評估、動態各季出手建議
//! - 公開文件與投資評估連結頁（SEC EDGAR / MOPS 等權威來源）
//! - 依所選時段與個股即時卜卦（梅花易數變體，納入 64 卦與動爻詳細說明）作為節奏與心理框架
//! - 分析文案加入更多白話解說，方便一般投資者理解
//! 僅供研究教育用途，不構成任何投資建議。真實優勢來自對生意本質的理解 + 紀律。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use chrono::{Datelike, Timelike, Utc};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, RichText, ScrollArea};
use egui_plot::{
    Bar, BarChart, BoxElem, BoxPlot, BoxSpread, CoordinatesFormatter, Corner, Legend, Line, Plot,
    PlotPoints, Points,
};
use serde_json::Value;

// ---------------------------------------------------------------------------
fn load_chinese_font(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\msjh.ttc",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\mingliu.ttc",
        r"C:\Windows\Fonts\kaiu.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ];
    let mut fonts = FontDefinitions::default();
    for path in candidates {
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert("chinese".to_owned(), FontData::from_owned(data));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "chinese".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "chinese".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

// ---------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq)]
enum PeriodPreset {
    M1,
    M3,
    M6,
    Y1,
    Y2,
    Y5,
}

impl PeriodPreset {
    fn label(self) -> &'static str {
        match self {
            PeriodPreset::M1 => "近 1 個月",
            PeriodPreset::M3 => "近 3 個月",
            PeriodPreset::M6 => "近 6 個月",
            PeriodPreset::Y1 => "近 1 年",
            PeriodPreset::Y2 => "近 2 年",
            PeriodPreset::Y5 => "近 5 年",
        }
    }
    fn yahoo_range(self) -> &'static str {
        match self {
            PeriodPreset::M1 => "1mo",
            PeriodPreset::M3 => "3mo",
            PeriodPreset::M6 => "6mo",
            PeriodPreset::Y1 => "1y",
            PeriodPreset::Y2 => "2y",
            PeriodPreset::Y5 => "5y",
        }
    }
    fn interval(self) -> &'static str {
        match self {
            PeriodPreset::M1 | PeriodPreset::M3 | PeriodPreset::M6 | PeriodPreset::Y1 => "1d",
            _ => "1wk",
        }
    }
}

// ---------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq)]
enum Market {
    US,
    TW,
}

impl Market {
    fn label(self) -> &'static str {
        match self {
            Market::US => "美股",
            Market::TW => "台股",
        }
    }
}

/// 美股前幾大熱門參考清單（可下拉選）
const US_HOT10: &[(&str, &str)] = &[
    ("GOOG", "Alphabet"),
    ("AAPL", "Apple"),
    ("MSFT", "Microsoft"),
    ("NVDA", "NVIDIA"),
    ("AMZN", "Amazon"),
    ("META", "Meta"),
    ("TSLA", "Tesla"),
    ("AMD", "AMD"),
    ("AVGO", "Broadcom"),
    ("MU", "Micron"),
    ("NFLX", "Netflix"),
    ("PLTR", "Palantir"),
    ("VOO", "Vanguard S&P500"),
    ("VT", "Vanguard Total World"),
    ("QQQ", "Invesco QQQ"),
    ("BRK-B", "Berkshire B"),
    ("KO", "Coca-Cola"),
    ("JPM", "JPMorgan"),
];

/// 台股前幾大熱門參考清單（Yahoo 代號需 .TW）
const TW_HOT10: &[(&str, &str)] = &[
    ("2330.TW", "台積電"),
    ("2317.TW", "鴻海"),
    ("2454.TW", "聯發科"),
    ("2308.TW", "台達電"),
    ("2382.TW", "廣達"),
    ("2303.TW", "聯電"),
    ("2881.TW", "富邦金"),
    ("2882.TW", "國泰金"),
    ("2412.TW", "中華電"),
    ("1301.TW", "台塑"),
    ("1216.TW", "統一"),
    ("0050.TW", "元大台灣50"),
    ("0056.TW", "元大高股息"),
    ("006208.TW", "富邦台50"),
    ("00878.TW", "國泰永續高股息"),
    ("00919.TW", "群益台灣精選高股息"),
];

fn normalize_ticker(raw: &str, market: Market) -> String {
    let t = raw.trim().to_uppercase().replace(" ", "");
    if t.is_empty() {
        return t;
    }
    match market {
        Market::US => t.replace(".TW", "").replace(".TWO", ""),
        Market::TW => {
            if t.ends_with(".TW") || t.ends_with(".TWO") {
                t
            } else if t.chars().all(|c| c.is_ascii_digit()) {
                format!("{}.TW", t)
            } else if t.contains('.') {
                t
            } else {
                // 純數字以外：仍嘗試加 .TW
                format!("{}.TW", t.trim_end_matches(".TW"))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 易經卜卦（依所選個股＋時段即時起卦）
// 以梅花易數變體：代號字元和＋時段序＋日期成數，定上下卦與動爻
// ---------------------------------------------------------------------------
const TRIGRAMS: [(&str, &str); 8] = [
    ("乾", "天"),
    ("兌", "澤"),
    ("離", "火"),
    ("震", "雷"),
    ("巽", "風"),
    ("坎", "水"),
    ("艮", "山"),
    ("坤", "地"),
];

/// 64 卦名稱（上卦 0-7 × 下卦 0-7）
const HEX_NAMES: [[&str; 8]; 8] = [
    // 上乾
    [
        "乾為天",
        "天澤履",
        "天火同人",
        "天雷無妄",
        "天風姤",
        "天水訟",
        "天山遁",
        "天地否",
    ],
    // 上兌
    [
        "澤天夬",
        "兌為澤",
        "澤火革",
        "澤雷隨",
        "澤風大過",
        "澤水困",
        "澤山咸",
        "澤地萃",
    ],
    // 上離
    [
        "火天大有",
        "火澤睽",
        "離為火",
        "火雷噬嗑",
        "火風鼎",
        "火水未濟",
        "火山旅",
        "火地晉",
    ],
    // 上震
    [
        "雷天大壯",
        "雷澤歸妹",
        "雷火豐",
        "震為雷",
        "雷風恆",
        "雷水解",
        "雷山小過",
        "雷地豫",
    ],
    // 上巽
    [
        "風天小畜",
        "風澤中孚",
        "風火家人",
        "風雷益",
        "巽為風",
        "風水渙",
        "風山漸",
        "風地觀",
    ],
    // 上坎
    [
        "水天需",
        "水澤節",
        "水火既濟",
        "水雷屯",
        "水風井",
        "坎為水",
        "水山蹇",
        "水地比",
    ],
    // 上艮
    [
        "山天大畜",
        "山澤損",
        "山火賁",
        "山雷頤",
        "山風蠱",
        "山水蒙",
        "艮為山",
        "山地剝",
    ],
    // 上坤
    [
        "地天泰",
        "地澤臨",
        "地火明夷",
        "地雷復",
        "地風升",
        "地水師",
        "地山謙",
        "坤為地",
    ],
];

/// 64 卦投資節奏主題（對應部位與心理節奏，非股價預測；覆蓋全部上下卦組合）
fn hex_theme(upper: usize, lower: usize) -> &'static str {
    // 索引：上卦 0乾 1兌 2離 3震 4巽 5坎 6艮 7坤
    match (upper, lower) {
        (0, 0) => "乾為天：強勢進取，宜有節度，防亢龍有悔（過剛則折）",
        (0, 1) => "天澤履：謹慎踐履，按紀律分批，勿踩空",
        (0, 2) => "天火同人：與志同者同行，選股重質不重量",
        (0, 3) => "天雷無妄：勿妄動，有據而後進",
        (0, 4) => "天風姤：邂逅之機，慎防短暫誘惑",
        (0, 5) => "天水訟：爭議與消耗，宜先止爭保本",
        (0, 6) => "天山遁：適時退守，保全實力，等待再起",
        (0, 7) => "天地否：閉塞待變，不宜強為，保留現金與耐心",
        (1, 0) => "澤天夬：決而有度，避免一次重押，果斷但留餘地",
        (1, 1) => "兌為澤：和悅溝通，留意變革與流動性風險",
        (1, 2) => "澤火革：變革之際，舊去新來，部位宜彈性",
        (1, 3) => "澤雷隨：順勢而為，勿逆大方向",
        (1, 4) => "澤風大過：過猶不及，防結構失衡",
        (1, 5) => "澤水困：困中求通，嚴控風險、縮減槓桿",
        (1, 6) => "澤山咸：感應而動，但須真心與紀律並重",
        (1, 7) => "澤地萃：聚合力量，仍需選股質量與驗證",
        (2, 0) => "火天大有：大有收穫之象，知止與再平衡更重要",
        (2, 1) => "火澤睽：睽違分離，意見分歧時宜獨立判斷",
        (2, 2) => "離為火：明察附麗，防過熱與估值透支",
        (2, 3) => "火雷噬嗑：咬合決斷，清除障礙後再推進",
        (2, 4) => "火風鼎：鼎新革故，適合長期布局與調整組合",
        (2, 5) => "火水未濟：未竟之事，耐心完成，持續驗證基本面",
        (2, 6) => "火山旅：行旅在外，靈活應變、輕裝簡從",
        (2, 7) => "火地晉：逐步顯現、順勢推進，勿急於求成",
        (3, 0) => "雷天大壯：壯盛須防過剛，分批優於追價",
        (3, 1) => "雷澤歸妹：名實須符，勿因短期名利衝動",
        (3, 2) => "雷火豐：豐盛之時，盛極防衰，提前規劃退出節奏",
        (3, 3) => "震為雷：動中有機，防衝動追高與情緒化",
        (3, 4) => "雷風恆：恆常持久，適合定額與長期持有",
        (3, 5) => "雷水解：解難之時，先化解風險再談進攻",
        (3, 6) => "雷山小過：小有過越，宜謹慎微調、勿大動",
        (3, 7) => "雷地豫：豫樂順暢，仍須防樂極生悲",
        (4, 0) => "風天小畜：蓄積待發，不宜躁進，先養實力",
        (4, 1) => "風澤中孚：先守信驗證，再求進展；誠信為本",
        (4, 2) => "風火家人：家和則興，重視長期關係與基本面",
        (4, 3) => "風雷益：增益之時，利人利己，可適度加碼驗證",
        (4, 4) => "巽為風：順入漸進，忌急躁加碼",
        (4, 5) => "風水渙：渙散之時，凝聚焦點、簡化持倉",
        (4, 6) => "風山漸：循序漸進，積小成大，適合定額",
        (4, 7) => "風地觀：觀而後動，先觀察再決策",
        (5, 0) => "水天需：需待時機，耐心等待雨過天晴",
        (5, 1) => "水澤節：節制有度，控制部位與槓桿",
        (5, 2) => "水火既濟：已成之局，防盛極轉衰，考慮再平衡",
        (5, 3) => "水雷屯：初生艱難，宜養精蓄銳、勿強求",
        (5, 4) => "水風井：井養不窮，重視可持續的現金流與護城河",
        (5, 5) => "坎為水：險中求進，嚴控風險與部位",
        (5, 6) => "水山蹇：蹇難當前，先求穩再求進",
        (5, 7) => "水地比：親比互助，選擇可靠標的與夥伴",
        (6, 0) => "山天大畜：厚積蓄勢，等待時機再擴大部位",
        (6, 1) => "山澤損：損下益上，必要時減碼保本",
        (6, 2) => "山火賁：文飾之美，勿只看表面繁華",
        (6, 3) => "山雷頤：頤養得正，重視基本面與現金流養分",
        (6, 4) => "山風蠱：整治弊病，清理持倉與錯誤決策",
        (6, 5) => "山水蒙：蒙昧待啟，先學習再重倉",
        (6, 6) => "艮為山：止而守成，待機而動",
        (6, 7) => "山地剝：剝落守成，優先防守與現金",
        (7, 0) => "地天泰：通達順暢，仍須防過與再平衡",
        (7, 1) => "地澤臨：臨近觀察，逐步驗證後再加碼",
        (7, 2) => "地火明夷：明夷艱困，韜光養晦、保存實力",
        (7, 3) => "地雷復：復甦回升，宜小步試探、確認後加",
        (7, 4) => "地風升：上升之勢，循序漸進、勿躁進",
        (7, 5) => "地水師：師出有名，紀律與策略並重",
        (7, 6) => "地山謙：謙遜穩健，適合長期定額與低調布局",
        (7, 7) => "坤為地：厚德載物，穩健累積與定期定額",
        _ => "審時度勢，先驗證再行動，部位以紀律為先",
    }
}

/// 六爻位置的一般投資節奏含義（配合本卦主題使用；384 爻以位置＋卦象組合詮釋）
fn yao_meaning(changing: usize) -> &'static str {
    match changing {
        1 => "初爻（最下）：事物初萌，宜觀察、小試、打基礎，不宜重倉或急於定論。白話：剛開始萌芽的階段，先用小金額試試水溫，把功課做足再考慮加大。",
        2 => "二爻：漸有進展，可適度參與，但仍需驗證與紀律。白話：有一點成績了，可以開始按計劃分批，但還是要設好停損，別一次買太多。",
        3 => "三爻：多凶少吉之位，容易過度或猶豫，宜審慎、防衝動。白話：容易飄飄然或猶豫不決的階段，特別要避免追高殺跌，嚴格照紀律走。",
        4 => "四爻：近君之位，機會與責任並增，可依計劃推進但防過剛。白話：比較接近決策關鍵點，可以按原定節奏加碼或減碼，但不要一次押太大。",
        5 => "五爻：尊位，多為有利之時，仍須守正與再平衡。白話：相對有利的位置，可以執行原本的布局計劃，但也要記得獲利後適當再平衡。",
        6 => "上爻（最上）：物極則反，宜知止、收斂、防盛極而衰。白話：已經到了頂端附近，這時候最重要的是「知道該停」，不要繼續加碼追高。",
        _ => "動爻提示變化之機，宜結合本卦主題與技術面、基本面綜合判斷。",
    }
}

fn divination_seed(ticker: &str, preset: PeriodPreset) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in ticker.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let p = match preset {
        PeriodPreset::M1 => 1u64,
        PeriodPreset::M3 => 3,
        PeriodPreset::M6 => 6,
        PeriodPreset::Y1 => 12,
        PeriodPreset::Y2 => 24,
        PeriodPreset::Y5 => 60,
    };
    h ^= p;
    h = h.wrapping_mul(0x100000001b3);
    let now = Utc::now();
    h ^= now.year() as u64;
    h = h.wrapping_mul(0x100000001b3);
    h ^= now.ordinal() as u64;
    h = h.wrapping_mul(0x100000001b3);
    h ^= now.hour() as u64;
    h
}

struct GuaResult {
    #[allow(dead_code)]
    upper: usize,
    #[allow(dead_code)]
    lower: usize,
    changing: usize, // 1..=6
    name: String,
    changed_name: String,
    theme: String,
    notes: Vec<String>,
}

fn perform_divination(ticker: &str, preset: PeriodPreset, m: &ComputedMetrics) -> GuaResult {
    let seed = divination_seed(ticker, preset);
    let upper = (seed % 8) as usize;
    let lower = ((seed / 8) % 8) as usize;
    let changing = (((seed / 64) % 6) as usize) + 1; // 1-6

    let name = HEX_NAMES[upper][lower].to_string();
    let theme = hex_theme(upper, lower).to_string();
    let yao_txt = yao_meaning(changing);

    // 變卦：動爻陰陽互變（梅花易數常見作法：動爻所在卦變）
    // 下卦三爻對應初、二、三；上卦三爻對應四、五、上
    let mut new_upper = upper;
    let mut new_lower = lower;
    if changing <= 3 {
        // 下卦變：以動爻序微調下卦索引，模擬爻變
        new_lower = (lower + changing) % 8;
    } else {
        new_upper = (upper + (changing - 3)) % 8;
    }
    let changed_name = HEX_NAMES[new_upper][new_lower].to_string();
    let changed_theme = hex_theme(new_upper, new_lower);

    let mut notes = Vec::new();
    notes.push(format!(
        "【起卦說明】採用梅花易數變體：以「股票代號字元碼＋分析時段序數＋當下年月日與時辰」為成數，定上卦、下卦與動爻。此為常用起卦方式之一，用於建立「節奏與心理框架」，不預測漲跌。"
    ));
    notes.push(format!(
        "【即時起卦】所選時段：{}｜代號：{}｜起卦時點：{}",
        preset.label(),
        ticker,
        Utc::now().format("%Y-%m-%d %H:%M UTC")
    ));
    notes.push(format!(
        "本卦：{}（上{}{}・下{}{}）｜動爻：第 {} 爻｜之卦：{}",
        name,
        TRIGRAMS[upper].0,
        TRIGRAMS[upper].1,
        TRIGRAMS[lower].0,
        TRIGRAMS[lower].1,
        changing,
        changed_name
    ));
    notes.push(format!(
        "本卦主題（64 卦之一）：{}",
        theme
    ));
    notes.push(format!(
        "動爻詳解（六爻位置之一，共 384 爻組合之位置含義）：{}",
        yao_txt
    ));
    notes.push(format!(
        "之卦主題：{}。之卦代表「發展趨勢／可能轉向」，可與本卦對照：本卦看當下節奏，之卦看後續提醒。",
        changed_theme
    ));
    notes.push(
        "白話理解：把卦象當成「今天適合用什麼心態與節奏」的提醒，而不是「明天會漲或會跌」的答案。真正決定報酬的是公司質量、買入價格與持有紀律。".into(),
    );

    // 依數據微調卦象解讀（技術面＋白話）
    if m.above_sma50 == Some(false) {
        notes.push(
            "技術面尚未站穩中期均線：本卦偏「待驗證／待認同」階段。白話：目前趨勢還沒被市場充分認可，先用小部位觀察或定額，等站穩均線再考慮加大，比較安心。".into(),
        );
    } else if m.above_sma20 == Some(true) && m.above_sma50 == Some(true) {
        notes.push(
            "均線結構偏多：較近「進展／顯現」之象，可依節奏分批，仍忌一次重押。白話：短中期平均成本線都站上了，趨勢比較健康，適合「回檔時分批買」，而不是看到大漲就一次梭哈。".into(),
        );
    } else {
        notes.push(
            "均線交雜整理：對應「先守信、再求進」；等關鍵均線方向明確後提高部位。白話：目前多空拉鋸，先按原定小額計劃走，等方向比較清楚再加碼，可以少很多情緒干擾。".into(),
        );
    }
    if let Some(rsi) = m.rsi14 {
        if rsi < 35.0 {
            notes.push(format!(
                "RSI≈{:.0} 偏弱：動爻提示「低位累積」較符合卦意，但仍需量能與基本面配合。白話：短線有點超賣，比較像「可能有反彈機會」的區間，但別只看 RSI 就重倉，還是要看公司有沒有持續賺錢的能力。",
                rsi
            ));
        } else if rsi > 70.0 {
            notes.push(format!(
                "RSI≈{:.0} 偏強：之卦提醒防過熱，不宜在此位置突然加大定額。白話：短線已經偏熱，這時候再大幅提高每期扣款金額，很容易買在相對高點；維持原本金額或略減比較穩。",
                rsi
            ));
        }
    }
    if let Some(r) = m.period_return_pct {
        if r < -15.0 {
            notes.push(format!(
                "所選時段報酬 {:+.1}%：回撤較深，卦象宜「厚積薄發」，定額優於追漲殺跌。白話：這段時間跌比較多，很多人會想「再等等」或「一次買回來攤平」；其實固定金額慢慢買，反而比較不容易買在更低的地方還繼續加碼。",
                r
            ));
        } else if r > 20.0 {
            notes.push(format!(
                "所選時段報酬 {:+.1}%：已有一段漲幅，之卦提醒「知止」與再平衡。白話：已經賺了一截，這時候最容易犯的錯是「全部繼續抱著不願意賣一點」；可以考慮把部分獲利轉成現金或更穩的標的，讓整體風險降下來。",
                r
            ));
        }
    }
    notes.push(
        "總原則：有信而後進（先確認基本面與趨勢）、有據而後守（用紀律停損／再平衡）、有盛而知止（漲多了記得減碼）。卦象僅供研究教育與心理節奏框架，絕不構成投資建議。真正的優勢來自對生意本質的理解與長期紀律。".into(),
    );

    GuaResult {
        upper,
        lower,
        changing,
        name,
        changed_name,
        theme,
        notes,
    }
}

#[derive(Clone)]
struct PriceBar {
    date: String,
    #[allow(dead_code)]
    ts: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
}

#[derive(Clone, Default)]
struct QuoteInfo {
    name: String,
    price: Option<f64>,
    prev_close: Option<f64>,
    market_cap: Option<f64>,
    pe: Option<f64>,
    eps: Option<f64>,
    fifty_two_high: Option<f64>,
    fifty_two_low: Option<f64>,
    volume: Option<f64>,
    avg_volume: Option<f64>,
}

#[derive(Clone, Default)]
struct ComputedMetrics {
    period_return_pct: Option<f64>,
    max_drawdown_pct: Option<f64>,
    volatility_ann_pct: Option<f64>,
    sma20: Option<f64>,
    sma50: Option<f64>,
    sma200: Option<f64>,
    rsi14: Option<f64>,
    above_sma20: Option<bool>,
    above_sma50: Option<bool>,
    above_sma200: Option<bool>,
    high: Option<f64>,
    low: Option<f64>,
    last_close: Option<f64>,
    // 專業延伸
    avg_volume_period: Option<f64>,
    last_volume: Option<f64>,
    volume_vs_avg: Option<f64>, // 最後一日量 / 區間均量
    dist_to_52w_high_pct: Option<f64>,
    dist_to_52w_low_pct: Option<f64>,
    trend_bias: String, // 偏多 / 整理 / 偏空
}

#[derive(Clone, Default)]
struct QuarterlyAdvice {
    quarter: String,
    stance: String,
    actions: Vec<String>,
    watch: Vec<String>,
}

#[derive(Clone, Default)]
struct DcaAnalysis {
    /// 適不適合定期定額的總評
    suitability: String,
    /// 建議每期金額佔「計劃總預算」的節奏說明
    pace: String,
    /// 明確結論（適合／謹慎／暫緩）
    verdict: String,
    /// 分析結果要點（含數據）
    findings: Vec<String>,
    /// 建議與原因（成對說明）
    recommendations: Vec<(String, String)>,
    /// 若採每期固定金額的示意
    example_note: String,
}

#[derive(Clone, Default)]
struct AnalysisBundle {
    quote: QuoteInfo,
    bars: Vec<PriceBar>,
    metrics: ComputedMetrics,
    suggestions: Vec<String>,
    risks: Vec<String>,
    hexagram_notes: Vec<String>,
    pro_notes: Vec<String>,
    quarterly: Vec<QuarterlyAdvice>,
    dca: DcaAnalysis,
    fetched_at: String,
    source_urls: Vec<(String, String)>,
    error: Option<String>,
}

// ---------------------------------------------------------------------------
fn http_client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(25))
        .build()?)
}

fn fetch_chart(ticker: &str, range: &str, interval: &str) -> Result<Vec<PriceBar>> {
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{}?range={}&interval={}&includePrePost=false",
        urlencoding::encode(ticker),
        range,
        interval
    );
    let client = http_client()?;
    let v: Value = client.get(&url).send()?.error_for_status()?.json()?;
    let result = v
        .pointer("/chart/result/0")
        .context("Yahoo chart: no result")?;
    let ts = result
        .pointer("/timestamp")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let q = result.pointer("/indicators/quote/0");
    let opens = q.and_then(|x| x.get("open")).and_then(|x| x.as_array());
    let highs = q.and_then(|x| x.get("high")).and_then(|x| x.as_array());
    let lows = q.and_then(|x| x.get("low")).and_then(|x| x.as_array());
    let closes = q.and_then(|x| x.get("close")).and_then(|x| x.as_array());
    let vols = q.and_then(|x| x.get("volume")).and_then(|x| x.as_array());

    let mut bars = Vec::new();
    for (i, t) in ts.iter().enumerate() {
        let t = match t.as_i64() {
            Some(x) => x,
            None => continue,
        };
        let close = closes
            .and_then(|a| a.get(i))
            .and_then(|x| x.as_f64())
            .unwrap_or(f64::NAN);
        if !close.is_finite() {
            continue;
        }
        let date = chrono::DateTime::from_timestamp(t, 0)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| t.to_string());
        bars.push(PriceBar {
            date,
            ts: t,
            open: opens
                .and_then(|a| a.get(i))
                .and_then(|x| x.as_f64())
                .unwrap_or(close),
            high: highs
                .and_then(|a| a.get(i))
                .and_then(|x| x.as_f64())
                .unwrap_or(close),
            low: lows
                .and_then(|a| a.get(i))
                .and_then(|x| x.as_f64())
                .unwrap_or(close),
            close,
            volume: vols
                .and_then(|a| a.get(i))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0),
        });
    }
    Ok(bars)
}

/// 自 chart 回應的 meta 解析報價（quoteSummary / v7 常回 401，chart 較穩定）
fn quote_from_chart_meta(meta: &Value) -> QuoteInfo {
    let f = |key: &str| meta.get(key).and_then(|x| x.as_f64());
    let s = |key: &str| {
        meta.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let name = {
        let n = s("longName");
        if n.is_empty() {
            s("shortName")
        } else {
            n
        }
    };
    QuoteInfo {
        name,
        price: f("regularMarketPrice"),
        prev_close: f("chartPreviousClose").or_else(|| f("previousClose")),
        market_cap: f("marketCap"), // meta 未必有
        pe: f("trailingPE"),
        eps: f("epsTrailingTwelveMonths"),
        fifty_two_high: f("fiftyTwoWeekHigh"),
        fifty_two_low: f("fiftyTwoWeekLow"),
        volume: f("regularMarketVolume"),
        avg_volume: f("averageDailyVolume3Month").or_else(|| f("averageVolume")),
    }
}

fn fetch_quote_summary_optional(ticker: &str) -> Option<QuoteInfo> {
    let url = format!(
        "https://query1.finance.yahoo.com/v10/finance/quoteSummary/{}?modules=price,summaryDetail,defaultKeyStatistics",
        urlencoding::encode(ticker)
    );
    let client = http_client().ok()?;
    let v: Value = client.get(&url).send().ok()?.json().ok()?;
    let r = v.pointer("/quoteSummary/result/0")?;
    let f = |path: &str| r.pointer(path).and_then(|x| x.as_f64());
    let s = |path: &str| {
        r.pointer(path)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let name = {
        let n = s("/price/longName");
        if n.is_empty() {
            s("/price/shortName")
        } else {
            n
        }
    };
    Some(QuoteInfo {
        name,
        price: f("/price/regularMarketPrice/raw"),
        prev_close: f("/price/regularMarketPreviousClose/raw"),
        market_cap: f("/price/marketCap/raw"),
        pe: f("/summaryDetail/trailingPE/raw")
            .or_else(|| f("/defaultKeyStatistics/trailingPE/raw")),
        eps: f("/defaultKeyStatistics/trailingEps/raw"),
        fifty_two_high: f("/summaryDetail/fiftyTwoWeekHigh/raw")
            .or_else(|| f("/price/fiftyTwoWeekHigh/raw")),
        fifty_two_low: f("/summaryDetail/fiftyTwoWeekLow/raw")
            .or_else(|| f("/price/fiftyTwoWeekLow/raw")),
        volume: f("/price/regularMarketVolume/raw"),
        avg_volume: f("/summaryDetail/averageVolume/raw"),
    })
}

fn merge_quote(primary: QuoteInfo, fallback: QuoteInfo) -> QuoteInfo {
    QuoteInfo {
        name: if primary.name.is_empty() {
            fallback.name
        } else {
            primary.name
        },
        price: primary.price.or(fallback.price),
        prev_close: primary.prev_close.or(fallback.prev_close),
        market_cap: primary.market_cap.or(fallback.market_cap),
        pe: primary.pe.or(fallback.pe),
        eps: primary.eps.or(fallback.eps),
        fifty_two_high: primary.fifty_two_high.or(fallback.fifty_two_high),
        fifty_two_low: primary.fifty_two_low.or(fallback.fifty_two_low),
        volume: primary.volume.or(fallback.volume),
        avg_volume: primary.avg_volume.or(fallback.avg_volume),
    }
}

fn fetch_quote(ticker: &str) -> Result<QuoteInfo> {
    // 優先 chart meta（穩定），再嘗試 quoteSummary 補市值／本益比
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{}?range=5d&interval=1d",
        urlencoding::encode(ticker)
    );
    let client = http_client()?;
    let v: Value = client.get(&url).send()?.error_for_status()?.json()?;
    let meta = v
        .pointer("/chart/result/0/meta")
        .cloned()
        .context("Yahoo chart meta missing")?;
    let mut q = quote_from_chart_meta(&meta);
    if let Some(extra) = fetch_quote_summary_optional(ticker) {
        q = merge_quote(extra, q);
    }
    // 若仍無現價，用最後收盤近似
    if q.price.is_none() {
        if let Some(closes) = v.pointer("/chart/result/0/indicators/quote/0/close") {
            if let Some(arr) = closes.as_array() {
                for x in arr.iter().rev() {
                    if let Some(c) = x.as_f64() {
                        if c.is_finite() {
                            q.price = Some(c);
                            break;
                        }
                    }
                }
            }
        }
    }
    Ok(q)
}

// ---------------------------------------------------------------------------
fn sma(closes: &[f64], n: usize) -> Option<f64> {
    if closes.len() < n || n == 0 {
        return None;
    }
    Some(closes[closes.len() - n..].iter().sum::<f64>() / n as f64)
}

fn rsi(closes: &[f64], period: usize) -> Option<f64> {
    if closes.len() < period + 1 {
        return None;
    }
    let mut gains = 0.0;
    let mut losses = 0.0;
    let start = closes.len() - period - 1;
    for i in start + 1..=start + period {
        let d = closes[i] - closes[i - 1];
        if d >= 0.0 {
            gains += d;
        } else {
            losses -= d;
        }
    }
    let ag = gains / period as f64;
    let al = losses / period as f64;
    if al < 1e-12 {
        return Some(100.0);
    }
    let rs = ag / al;
    Some(100.0 - 100.0 / (1.0 + rs))
}

fn max_drawdown(closes: &[f64]) -> Option<f64> {
    if closes.is_empty() {
        return None;
    }
    let mut peak = closes[0];
    let mut mdd = 0.0;
    for &c in closes {
        if c > peak {
            peak = c;
        }
        if peak > 0.0 {
            let dd = (c - peak) / peak * 100.0;
            if dd < mdd {
                mdd = dd;
            }
        }
    }
    Some(mdd)
}

fn realized_vol_ann(closes: &[f64]) -> Option<f64> {
    if closes.len() < 5 {
        return None;
    }
    let mut rets = Vec::new();
    for i in 1..closes.len() {
        if closes[i - 1] > 0.0 {
            rets.push((closes[i] / closes[i - 1]).ln());
        }
    }
    if rets.is_empty() {
        return None;
    }
    let mean = rets.iter().sum::<f64>() / rets.len() as f64;
    let var = rets.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / rets.len() as f64;
    Some(var.sqrt() * (252.0_f64).sqrt() * 100.0)
}

fn compute_metrics(bars: &[PriceBar], quote: &QuoteInfo) -> ComputedMetrics {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let last = closes.last().copied();
    let first = closes.first().copied();
    let period_return = match (first, last) {
        (Some(f), Some(l)) if f > 0.0 => Some((l / f - 1.0) * 100.0),
        _ => None,
    };
    let sma20 = sma(&closes, 20);
    let sma50 = sma(&closes, 50.min(closes.len().max(1)));
    let sma200 = if closes.len() >= 60 {
        sma(&closes, 200.min(closes.len()))
    } else {
        None
    };
    let last_c = last.unwrap_or(0.0);
    let above20 = sma20.map(|s| last_c > s);
    let above50 = sma50.map(|s| last_c > s);
    let above200 = sma200.map(|s| last_c > s);

    let avg_vol = if !bars.is_empty() {
        Some(bars.iter().map(|b| b.volume).sum::<f64>() / bars.len() as f64)
    } else {
        None
    };
    let last_vol = bars.last().map(|b| b.volume);
    let vol_vs = match (last_vol, avg_vol) {
        (Some(lv), Some(av)) if av > 0.0 => Some(lv / av),
        _ => None,
    };

    let dist_hi = match (last, quote.fifty_two_high) {
        (Some(c), Some(h)) if h > 0.0 => Some((c / h - 1.0) * 100.0),
        _ => None,
    };
    let dist_lo = match (last, quote.fifty_two_low) {
        (Some(c), Some(l)) if l > 0.0 => Some((c / l - 1.0) * 100.0),
        _ => None,
    };

    let trend_bias = match (above20, above50, above200) {
        (Some(true), Some(true), Some(true)) => "偏多（多頭排列傾向）",
        (Some(false), Some(false), Some(false)) => "偏空（空頭排列傾向）",
        (Some(true), Some(true), _) => "短多、中期待確認",
        (Some(false), Some(false), _) => "短空、中期偏弱",
        _ => "整理／結構混雜",
    }
    .to_string();

    ComputedMetrics {
        period_return_pct: period_return,
        max_drawdown_pct: max_drawdown(&closes),
        volatility_ann_pct: realized_vol_ann(&closes),
        sma20,
        sma50,
        sma200,
        rsi14: rsi(&closes, 14),
        above_sma20: above20,
        above_sma50: above50,
        above_sma200: above200,
        high: closes.iter().cloned().reduce(f64::max),
        low: closes.iter().cloned().reduce(f64::min),
        last_close: last,
        avg_volume_period: avg_vol,
        last_volume: last_vol,
        volume_vs_avg: vol_vs,
        dist_to_52w_high_pct: dist_hi,
        dist_to_52w_low_pct: dist_lo,
        trend_bias,
    }
}

fn build_analysis(
    ticker: &str,
    preset: PeriodPreset,
    m: &ComputedMetrics,
    q: &QuoteInfo,
    gua: &GuaResult,
    market: Market,
) -> (
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<QuarterlyAdvice>,
) {
    let mut sug = Vec::new();
    let mut risks = Vec::new();
    let hex = gua.notes.clone();
    let mut pro = Vec::new();

    // —— 客觀建議（依所選時段數據 + 長期投資紀律） ——
    if let Some(r) = m.period_return_pct {
        if r > 20.0 {
            sug.push(format!(
                "所選時段報酬 {:+.1}%：漲幅已大。長期投資者此時更應檢視「估值是否透支成長」與再平衡需求，避免因過去報酬而一次重押或忽視風險。",
                r
            ));
        } else if r > 10.0 {
            sug.push(format!(
                "所選時段報酬 {:+.1}%：偏強。追價需量能、估值與基本面同步配合，單筆新倉宜控制在新增資金 20–30% 以內。",
                r
            ));
        } else if r > 0.0 {
            sug.push(format!(
                "所選時段報酬 {:+.1}%：溫和上漲，較適合分批布局而非追高；回檔至均線附近是較佳節奏點。",
                r
            ));
        } else if r > -12.0 {
            sug.push(format!(
                "所選時段報酬 {:+.1}%：小幅回檔；若基本面與護城河未惡化，可作為觀察性或輕倉定額布局參考。",
                r
            ));
        } else {
            risks.push(format!(
                "所選時段報酬 {:+.1}%：回撤較深。不宜機械式攤平；先確認支撐、財報質量與產業前景，再決定是否用定額或分批承接。",
                r
            ));
        }
    }
    if let Some(rsi) = m.rsi14 {
        if rsi < 30.0 {
            sug.push(format!(
                "RSI(14)≈{:.1}：近超賣區，短線反彈機率上升，但仍需量能與結構確認；可規劃小比例觀察倉，嚴格設定停損。",
                rsi
            ));
        } else if rsi > 70.0 {
            risks.push(format!("RSI(14)≈{:.1}：偏超買，短線追價風險高；已有獲利可考慮分批停利或提高移動防守。", rsi));
        } else if rsi > 60.0 {
            sug.push(format!("RSI(14)≈{:.1}：偏強區間，新倉宜更挑剔進場點，避免情緒化追價。", rsi));
        } else {
            sug.push(format!("RSI(14)≈{:.1}：中性區間，決策重心放在均線結構、量能與基本面。", rsi));
        }
    }
    match (m.above_sma20, m.above_sma50, m.above_sma200) {
        (Some(true), Some(true), Some(true)) => {
            sug.push("站上 20／50／200 日均線（多頭排列傾向）：趨勢結構偏多。長期布局可於回測均線時分批，而非追日間高點。".into());
        }
        (Some(false), Some(false), Some(false)) => {
            risks.push("低於主要均線，中短期結構偏弱；屬「待市場重新認同」階段。優先保留現金或極輕倉，等站回再提高部位。".into());
        }
        (Some(true), Some(true), _) => {
            sug.push("短中期均線偏多、長期待確認：可輕度分批，但需密切觀察 200 日線方向。".into());
        }
        _ => sug.push("均線多空交雜，屬整理／修復階段；宜等站回關鍵均線且量能配合後再提高部位。".into()),
    }
    if let Some(mdd) = m.max_drawdown_pct {
        if mdd < -25.0 {
            risks.push(format!(
                "區間最大回撤 {:.1}%：波動劇烈。加碼節奏必須保守，並事先定義可承受的最大回撤與應對規則。",
                mdd
            ));
        } else if mdd < -15.0 {
            risks.push(format!(
                "區間最大回撤 {:.1}%，波動不小，部位與定額節奏宜與自身風險承受度嚴格匹配。",
                mdd
            ));
        }
    }
    if let Some(c) = m.last_close.or(q.price) {
        if let (Some(lo), Some(hi)) = (m.low, m.high) {
            let mid = (lo + hi) / 2.0;
            if c < mid * 0.90 {
                sug.push(format!(
                    "現價 {:.2} 相對所選區間中位明顯偏下，具備較佳分批／定額觀察價值（仍需基本面配合）。",
                    c
                ));
            } else if c > mid * 1.10 {
                risks.push(format!(
                    "現價 {:.2} 相對所選區間中位偏上，追高需更嚴謹的停損、部位控管與估值檢查。",
                    c
                ));
            }
        }
    }
    sug.push("長期投資核心原則：選對優質生意 + 合理價格分批買入 + 時間複利 + 嚴格風險控管。技術指標與卦象僅輔助「節奏與心理框架」，不能取代對公司本質的理解。".into());
    if let Some(v) = m.volatility_ann_pct {
        if v > 35.0 {
            sug.push(format!(
                "年化波動約 {:.1}% 偏高：建議降低單一標的權重、拉長分批節奏，並事先寫下最大可接受回撤與應對規則。",
                v
            ));
        }
    }

    // —— 專業面（長期投資者視角） ——
    pro.push(format!(
        "分析標的：{}（{}）｜時段：{}｜趨勢判定：{}",
        ticker,
        q.name,
        preset.label(),
        m.trend_bias
    ));
    if let Some(r) = m.volume_vs_avg {
        pro.push(format!(
            "末日成交量相對區間均量約 {:.0}%：{}",
            r * 100.0,
            if r < 0.7 {
                "量能偏弱，反彈確認力不足；長期布局宜等量價配合"
            } else if r > 1.5 {
                "量能顯著放大，需分辨是機構吸籌、突破確認或恐慌出貨"
            } else if r > 1.2 {
                "量能放大，需結合價格位置判斷意圖"
            } else {
                "量能大致正常"
            }
        ));
    }
    if let Some(d) = m.dist_to_52w_high_pct {
        pro.push(format!(
            "距 52 週高約 {:+.1}%：{}",
            d,
            if d > -5.0 {
                "接近歷史高檔，長期投資者宜檢視估值與再平衡需求，避免情緒追高"
            } else if d < -25.0 {
                "深度回檔區間，若基本面未惡化，長期定額或分批有較佳安全邊際"
            } else {
                "中等回檔，適合用分批節奏而非一次重倉"
            }
        ));
    }
    if let Some(d) = m.dist_to_52w_low_pct {
        pro.push(format!("距 52 週低約 {:+.1}%。", d));
    }
    if let Some(pe) = q.pe {
        pro.push(format!(
            "本益比約 {:.1}：{}",
            pe,
            if pe > 40.0 {
                "估值明顯偏貴，長期持有需強勁且可持續的成長與高 ROIC 支撐；否則等待更好進場點"
            } else if pe > 28.0 {
                "估值偏高，更需驗證成長質量、自由現金流與競爭護城河"
            } else if pe < 15.0 {
                "相對便宜，需排除結構性衰退或一次性利空；便宜不代表一定值得"
            } else {
                "估值大致中性，重點在成長能否持續、資本配置是否創造股東價值"
            }
        ));
    } else {
        pro.push("本益比資料暫缺：仍應優先檢視營收成長、毛利率走勢與自由現金流。".into());
    }
    if let Some(mc) = q.market_cap {
        if mc > 5e11 {
            pro.push(format!("市值約 {:.1} 千億美元等級：大型權值股，流動性佳，但成長速度通常較中小型慢。", mc / 1e11));
        } else if mc > 1e11 {
            pro.push(format!("市值約 {:.2} 千億美元等級。", mc / 1e11));
        } else {
            pro.push(format!("市值約 {:.0} 億美元等級：波動可能較大，部位控管更重要。", mc / 1e8));
        }
    }
    pro.push("長期投資核心檢查清單：① 商業模式是否具備持續性護城河（品牌、網絡效應、轉換成本、規模經濟）② 營收與獲利成長是否可持續且資本效率高（ROIC > WACC）③ 自由現金流能否支持再投資或股東回報（股息／回購）④ 管理層資本配置紀錄與誠信 ⑤ 產業結構與競爭格局是否有利 ⑥ 估值是否提供足夠安全邊際。".into());
    pro.push("價量與結構：健康多頭常見「上漲放量、回檔縮量」；若出現「跌破關鍵均線或支撐 + 放量」，優先降低風險暴露。技術僅輔助節奏，不能取代對生意本質的理解。".into());
    pro.push("部位與風險管理原則（長期獲利者共通）：單一標的建議不超過總投資組合 8–15%（視信心與波動調整）；新增資金採分批；預設最大可接受回撤並事先寫下應對規則；避免使用高槓桿進行長期持有。".into());
    pro.push(format!(
        "卦象對應：本卦「{}」→ 之卦「{}」（動爻第 {} 爻）。建議將「{}」作為「部位節奏與心理框架」參考，而非預測股價方向。真正的優勢來自對公司與產業的深度理解 + 紀律執行。",
        gua.name, gua.changed_name, gua.changing, gua.theme
    ));

    // —— 波動率與部位建議 ——
    if let Some(v) = m.volatility_ann_pct {
        let size_hint = if v > 45.0 {
            "高波動（>45%）：建議單一標的佔總組合比重更低（例如 5–10%），單筆新倉更小，分批次數增加"
        } else if v > 30.0 {
            "中高波動（30–45%）：單一標的建議控制在 8–12%，分批節奏拉長"
        } else if v > 18.0 {
            "中等波動（18–30%）：可依一般 8–15% 上限操作，仍需預設最大回撤規則"
        } else {
            "相對低波動（<18%）：波動較可控，但仍需注意估值與基本面，避免過度集中"
        };
        pro.push(format!(
            "年化已實現波動約 {:.1}% → {}",
            v, size_hint
        ));
    }

    // —— 市場別專屬提醒 ——
    match market {
        Market::TW => {
            pro.push("【台股專屬提醒】半導體與供應鏈權重高，單一產業／單一公司（如台積電生態系）集中度風險需特別控管；外資流向與新台幣匯率會顯著影響報酬；除權息與稅負也應納入長期計算。建議核心部位搭配較分散的 ETF（0050／006208 等）降低單一股票風險。".into());
        }
        Market::US => {
            pro.push("【美股專屬提醒】大型科技股估值與利率敏感度高，需定期檢視成長是否跟上估值；跨市場投資者請注意匯率、稅務（預扣稅、報稅）與交易時段差異。長期組合宜包含一定比例的寬基指數（VOO／VT／QQQ）以降低個股與產業集中風險。".into());
        }
    }

    pro.push("提醒：公開數據有延遲與缺漏；美股與台股交易時段、稅務、匯率皆會影響實質報酬。正式決策務必核對公司最新 IR、年報／10-K、法說會與監管申報。".into());

    risks.push("公開 API 有延遲與可能不完整；正式決策請核對公司 IR 與監管申報。".into());
    risks.push("本程式僅供研究教育，不構成任何投資建議；基本面、估值與風險承受度須每季甚至每月重估。".into());
    risks.push("歷史回測與技術指標無法保證未來表現；市場可能長時間偏離合理價值。".into());

    // —— 未來各季出手建議（依當前日期動態計算標籤 + 數據 + 卦象） ——
    let weak = m.above_sma50 == Some(false) || m.above_sma20 == Some(false);
    let oversold = m.rsi14.map(|r| r < 35.0).unwrap_or(false);
    let strong = m.above_sma20 == Some(true) && m.above_sma50 == Some(true);
    let theme_wait = gua.theme.contains("待")
        || gua.theme.contains("止")
        || gua.theme.contains("守")
        || gua.theme.contains("否")
        || gua.theme.contains("遁")
        || gua.theme.contains("剝");
    let theme_progress = gua.theme.contains("進")
        || gua.theme.contains("晉")
        || gua.theme.contains("顯")
        || gua.theme.contains("泰")
        || gua.theme.contains("升")
        || gua.theme.contains("大畜");

    // 動態產生未來四季標籤（以當前月份為基準）
    let now = Utc::now();
    let (y, mth) = (now.year(), now.month());
    let q_labels = {
        let mut labels = Vec::new();
        let mut yy = y;
        let mut mm = mth;
        for i in 0..4 {
            // 每個「季」約涵蓋 3 個月
            let start_m = mm;
            let end_m = if mm + 2 > 12 { (mm + 2) % 12 } else { mm + 2 };
            let end_y = if mm + 2 > 12 { yy + 1 } else { yy };
            let label = if i == 0 {
                format!("近季（約 {}/{} ～ {}/{}）", yy, start_m, end_y, end_m)
            } else {
                format!("第{}季展望（約 {}/{} ～ {}/{}）", i + 1, yy, start_m, end_y, end_m)
            };
            labels.push(label);
            mm += 3;
            if mm > 12 {
                mm -= 12;
                yy += 1;
            }
        }
        labels
    };

    let q1 = QuarterlyAdvice {
        quarter: q_labels[0].clone(),
        stance: if weak || theme_wait {
            "觀察／試探布局".into()
        } else if theme_progress {
            "分批建立".into()
        } else {
            "審慎分批".into()
        },
        actions: {
            let mut a = Vec::new();
            if weak {
                a.push("以所選區間低點與 20 日均線是否守穩為第一決策點；未守穩不提高部位。".into());
                if oversold {
                    a.push(
                        "RSI 偏低，可規劃「觀察性」小比例資金（如新增資金 15–25%），嚴格停損邏輯。"
                            .into(),
                    );
                } else {
                    a.push("結構仍弱時優先保留現金，等站回 20 日均線再動第一批。".into());
                }
            } else {
                a.push("結構偏多時，回檔至 20 日均線附近可分批，而非追日間高點。".into());
                a.push("第一批建議不超過新增資金 25–30%（高波動標的宜更低）。".into());
            }
            a.push(format!(
                "對齊本卦「{}」：本季以驗證為主，勿把信仰當加碼理由。",
                gua.name
            ));
            a
        },
        watch: vec![
            "成交量：反彈是否放量".into(),
            "關鍵均線（20／50 日）方向".into(),
            "下一季財報／指引中的現金流與成長表述".into(),
            "若為台股：外資動向與新台幣匯率變化".into(),
        ],
    };

    let q2 = QuarterlyAdvice {
        quarter: q_labels[1].clone(),
        stance: "趨勢確認期".into(),
        actions: vec![
            if strong {
                "若已站穩 50 日均線且量能配合，可考慮第二批（新增資金約 25–35%，視波動調整）。".into()
            } else {
                "等待站回關鍵均線且量能配合，再執行第二批；否則維持核心、不加碼。".into()
            },
            "核對最新財報：營收成長、營業利益率、自由現金流、ROIC。".into(),
            format!(
                "之卦「{}」提示：若股價漲但基本面未改善，暫緩追價。",
                gua.changed_name
            ),
        ],
        watch: vec![
            "壓力區能否有效突破並站穩".into(),
            "產業需求與同業資本支出數據".into(),
            "估值是否偏離成長所能支撐".into(),
        ],
    };

    let q3 = QuarterlyAdvice {
        quarter: q_labels[2].clone(),
        stance: if theme_progress {
            "進展檢視與加碼評估".into()
        } else {
            "結構再確認".into()
        },
        actions: vec![
            "若已站上 50／200 日均線帶，可評估第三批或將核心轉「持有 + 再平衡」。".into(),
            "檢視增量 ROIC／FCF 是否跟上資本支出；未跟上則降低新增比例。".into(),
            "避免在財報前一日一次性重倉；重大事件前後縮小新倉。".into(),
        ],
        watch: vec![
            "200 日均線方向與斜率".into(),
            "管理層對中長期成長的措辭".into(),
            "同業競爭與需求數據".into(),
        ],
    };

    let q4 = QuarterlyAdvice {
        quarter: q_labels[3].clone(),
        stance: "成果與再配置".into(),
        actions: vec![
            "以現金流與 ROIC 走勢決定：續抱核心、減碼或戰略性加碼。".into(),
            "若情境偏「成長成功但股東回報差」，降低權重、提高現金或對沖。".into(),
            "定期定額者：此時檢視平均成本與目標權重，避免無限加碼；必要時再平衡。".into(),
            format!(
                "對照卦象節奏「{} → {}」：先累積、再確認、後知止。",
                gua.name, gua.changed_name
            ),
        ],
        watch: vec![
            "全年 CapEx vs 營業現金流".into(),
            "市占與產業預算流向".into(),
            "估值是否遠高於成長所能支撐".into(),
            "組合整體集中度與風險暴露是否需要調整".into(),
        ],
    };

    if sug.is_empty() {
        sug.push("已完成區間計算；請結合專業面、卦象與各季建議綜合判斷。".into());
    }

    (sug, risks, hex, pro, vec![q1, q2, q3, q4])
}

fn build_dca(
    ticker: &str,
    preset: PeriodPreset,
    m: &ComputedMetrics,
    q: &QuoteInfo,
    bars: &[PriceBar],
    gua: &GuaResult,
) -> DcaAnalysis {
    let mut findings = Vec::new();
    let mut recs: Vec<(String, String)> = Vec::new();

    let ret = m.period_return_pct;
    let mdd = m.max_drawdown_pct;
    let vol = m.volatility_ann_pct;
    let rsi = m.rsi14;
    let last = m.last_close.or(q.price);

    // 模擬：若在區間內「等額買入」每個交易日／每根K，平均成本 vs 期末價
    let (sim_note, sim_edge) = if bars.len() >= 5 {
        let n = bars.len() as f64;
        let unit = 1000.0;
        let mut shares = 0.0;
        let mut cost = 0.0;
        for b in bars {
            if b.close > 0.0 {
                let sh = unit / b.close;
                shares += sh;
                cost += unit;
            }
        }
        let avg = if shares > 0.0 { cost / shares } else { 0.0 };
        let end = bars.last().map(|b| b.close).unwrap_or(0.0);
        let pnl_pct = if avg > 0.0 {
            (end / avg - 1.0) * 100.0
        } else {
            0.0
        };
        (
            format!(
                "示意回測（非實盤）：若所選時段內對每一根K線投入固定金額，平均成本約 {:.2}，期末收盤 {:.2}，相對平均成本約 {:+.1}%（共約 {:.0} 期）。",
                avg, end, pnl_pct, n
            ),
            pnl_pct,
        )
    } else {
        ("樣本不足，略過等額買入示意回測。".into(), 0.0)
    };
    findings.push(sim_note);
    findings.push(format!(
        "起卦對應：本卦「{}」→ 之卦「{}」（{}）。定額節奏建議對齊卦象主題。",
        gua.name, gua.changed_name, gua.theme
    ));

    if let Some(r) = ret {
        findings.push(format!(
            "所選時段（{}）報酬約 {:+.1}%：定期定額在「先跌後漲」時較易降低平均成本；單邊急漲區間則後期買入成本偏高。",
            preset.label(), r
        ));
    }
    if let Some(d) = mdd {
        findings.push(format!(
            "區間最大回撤約 {:.1}%：回撤越大，定額愈能在低位累積股數，但也代表帳面波動更劇烈，需能承受過程。",
            d
        ));
    }
    if let Some(v) = vol {
        findings.push(format!(
            "年化已實現波動約 {:.1}%：波動高有利「低位多買、高位少買」的股數效果，但心理壓力與資金節奏要求也更高。",
            v
        ));
    }
    if let Some(rs) = rsi {
        findings.push(format!(
            "目前 RSI(14)≈{:.1}：{}",
            rs,
            if rs < 35.0 {
                "偏弱／近超賣，定額在此區啟動或維持，較符合「不追高」原則。"
            } else if rs > 65.0 {
                "偏強，若此時才新增大額定額，短期買在相對高位的機率較高。"
            } else {
                "中性，定額重點在紀律與總預算，而非擇時單點。"
            }
        ));
    }
    findings.push(format!("趨勢結構：{}。", m.trend_bias));
    if let Some(c) = last {
        findings.push(format!(
            "參考現價／最新收盤約 {:.2}（{}）；建議以 SMA20／50 與所選時段高低作為定額節奏觀察，非預測目標價。",
            c, ticker
        ));
    }

    // 總評邏輯
    let mut score = 50i32;
    if let Some(d) = mdd {
        if d < -15.0 {
            score += 10;
        }
        if d < -25.0 {
            score += 5;
        }
    }
    if let Some(v) = vol {
        if (18.0..40.0).contains(&v) {
            score += 8;
        }
        if v > 45.0 {
            score -= 5;
        }
    }
    if m.above_sma50 == Some(false) && m.above_sma20 == Some(false) {
        score += 5;
    }
    if m.above_sma20 == Some(true) && m.above_sma50 == Some(true) && m.above_sma200 == Some(true) {
        score -= 5;
    }
    if let Some(rs) = rsi {
        if rs > 70.0 {
            score -= 10;
        }
        if rs < 30.0 {
            score += 8;
        }
    }
    if sim_edge > 5.0 {
        score += 5;
    }
    if sim_edge < -10.0 {
        score -= 5;
    }
    // 卦象微調
    if gua.theme.contains("待") || gua.theme.contains("止") || gua.theme.contains("守") {
        score += 3; // 偏等待時定額更合適
    }
    if gua.theme.contains("過熱") || gua.theme.contains("強勢") {
        score -= 3;
    }
    score = score.clamp(15, 90);

    let (verdict, suitability, pace) = if score >= 65 {
        (
            "適合以定期定額為主軸（搭配條件式暫停）".into(),
            format!("綜合評分約 {}/100：所選時段的波動與回撤，使「分批買入」比單筆進場更合理。長期投資者最容易犯的錯誤是「只敢在漲時買、跌時不敢買」；定額正是對抗此行為偏差的有效工具。卦象「{}」亦支持持續累積。", score, gua.name),
            "建議維持固定週期與固定金額；僅在基本面惡化或跌破預設防守價時暫停，而不是因短線上漲就停扣。長期複利來自「時間在市場」而非精準擇時。".into(),
        )
    } else if score >= 45 {
        (
            "可執行定期定額，但應降低單期金額或拉長間隔".into(),
            format!("綜合評分約 {}/100：定額仍優於情緒化買賣，但目前位置或波動使「全額積極定額」的性價比一般。對齊之卦「{}」。真正的優勢仍來自選對優質標的並長期持有。", score, gua.changed_name),
            "建議單期金額降為原計畫的 50–70%，或週期由每 10 天改為每 15–20 天，保留彈性資金。".into(),
        )
    } else {
        (
            "暫緩新增大額定期定額，先觀察結構".into(),
            format!("綜合評分約 {}/100：偏強超買、或風險訊號較多時，新開／加大定額容易買在相對高位。卦象提醒知止。即使定額，也要避免在明顯過熱時大幅提高金額。", score),
            "已有定額可考慮「維持但不加碼」；新建計畫建議等 RSI 回落或站穩關鍵均線後再啟動。品質優先於時機。".into(),
        )
    };

    recs.push((
        "採用固定金額、固定週期（例如每 10～15 日固定金額）".into(),
        format!("原因：所選時段若存在明顯回撤與中等以上波動，固定金額能在低價自動買入較多股數，降低「只敢在漲時買」的行為偏差。這是長期投資者對抗人性的有效紀律工具。與本卦「{}」的累積節奏一致。", gua.name),
    ));
    recs.push((
        "設定明確暫停／減額條件，而非無限加碼".into(),
        "原因：客觀數據若出現「跌破關鍵均線支撐 + 基本面惡化（營收/FCF 持續下滑、護城河受損）」屬企業價值風險，定額無法對沖；暫停或減額是風控，而非擇時炫技。同時設定「目標權重上限」，避免單一標的過度集中。".into(),
    ));
    recs.push((
        "優先選擇有護城河與可持續現金流的標的做定額".into(),
        "原因：定期定額放大「時間」的力量，但若標的本身長期價值創造力不足，時間反而成為敵人。技術與卦象只輔助節奏，選股質量才是長期報酬的決定因素。".into(),
    ));
    if m.above_sma50 == Some(false) {
        recs.push((
            "結構偏弱階段：定額優於一次重押".into(),
            "原因：目前未站上 50 日均線（或等價結構偏弱），單筆大額買入的時機風險高；定額把風險分散到多個時點，與卦象「先驗證再進展」一致。".into(),
        ));
    } else {
        recs.push((
            "結構已轉強時：定額可續作，但單期勿突然加倍".into(),
            "原因：均線偏多時股價往往已反映部分樂觀預期；突然提高每期金額等於變相追高，會削弱定額的平均成本優勢。".into(),
        ));
    }
    if let Some(rs) = rsi {
        if rs > 65.0 {
            recs.push((
                "RSI 偏高時可暫緩「加碼型」定額".into(),
                format!("原因：RSI≈{:.0} 顯示短線買盤較熱，此時增加定額金額，邊際股數偏少，等待回檔再維持原金額較符合紀律與之卦提示。", rs),
            ));
        }
    }
    if let Some(d) = mdd {
        if d > -8.0 {
            recs.push((
                "區間回撤很淺：對定額「攤平效果」期望勿過高".into(),
                format!("原因：最大回撤僅約 {:.1}%，低位籌碼累積有限；定額主要價值轉為「強迫儲蓄與紀律」，而非大幅壓低成本。", d),
            ));
        }
    }
    recs.push((
        format!("與卦象節奏對齊：{} → {}", gua.name, gua.changed_name),
        format!("原因：本卦重「{}」；之卦提示後續轉折。定額對應「持續累積」，各季財報與現金流對應「驗證」，兩者分開才不會把信仰當加碼理由。", gua.theme),
    ));

    let example_note = format!(
        "示意：若計畫總預算固定，可按本頁總評決定全額／減額／暫緩；各季出手建議頁再決定特定季是否提高或暫停。當前標的 {}、時段 {}。",
        ticker, preset.label()
    );

    DcaAnalysis {
        suitability,
        pace,
        verdict,
        findings,
        recommendations: recs,
        example_note,
    }
}

fn run_fetch(ticker: &str, preset: PeriodPreset, market: Market) -> AnalysisBundle {
    let mut sources = vec![
        (
            "Yahoo Finance".into(),
            format!("https://finance.yahoo.com/quote/{}", ticker),
        ),
    ];
    match market {
        Market::US => {
            sources.push((
                "SEC EDGAR".into(),
                "https://www.sec.gov/edgar/searchedgar/companysearch.html".into(),
            ));
        }
        Market::TW => {
            sources.push((
                "公開資訊觀測站".into(),
                "https://mops.twse.com.tw/mops/web/index".into(),
            ));
            sources.push((
                "台灣證券交易所".into(),
                "https://www.twse.com.tw/".into(),
            ));
        }
    }
    let mut bundle = AnalysisBundle {
        fetched_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
        source_urls: sources,
        ..Default::default()
    };
    match fetch_quote(ticker) {
        Ok(q) => bundle.quote = q,
        Err(e) => {
            bundle.error = Some(format!("報價擷取失敗：{}", e));
        }
    }
    match fetch_chart(ticker, preset.yahoo_range(), preset.interval()) {
        Ok(bars) if !bars.is_empty() => {
            // 用 K 線補齊仍缺的報價欄位
            if let Some(last) = bars.last() {
                if bundle.quote.price.is_none() {
                    bundle.quote.price = Some(last.close);
                }
                if bundle.quote.volume.is_none() && last.volume > 0.0 {
                    bundle.quote.volume = Some(last.volume);
                }
                if bundle.quote.name.is_empty() {
                    bundle.quote.name = ticker.to_string();
                }
            }
            if bundle.quote.avg_volume.is_none() {
                let avg = bars.iter().map(|b| b.volume).sum::<f64>() / bars.len() as f64;
                bundle.quote.avg_volume = Some(avg);
            }
            if bundle.quote.fifty_two_high.is_none() {
                bundle.quote.fifty_two_high = bars
                    .iter()
                    .map(|b| b.high)
                    .fold(None, |a, b| Some(a.map_or(b, |x: f64| x.max(b))));
            }
            if bundle.quote.fifty_two_low.is_none() {
                bundle.quote.fifty_two_low = bars
                    .iter()
                    .map(|b| b.low)
                    .fold(None, |a, b| Some(a.map_or(b, |x: f64| x.min(b))));
            }
            if bundle.quote.prev_close.is_none() && bars.len() >= 2 {
                bundle.quote.prev_close = Some(bars[bars.len() - 2].close);
            }
            bundle.bars = bars;
            bundle.metrics = compute_metrics(&bundle.bars, &bundle.quote);
            // 依所選時段與個股即時卜卦
            let gua = perform_divination(ticker, preset, &bundle.metrics);
            let (s, r, h, p, q) =
                build_analysis(ticker, preset, &bundle.metrics, &bundle.quote, &gua, market);
            bundle.suggestions = s;
            bundle.risks = r;
            bundle.hexagram_notes = h;
            bundle.pro_notes = p;
            bundle.quarterly = q;
            bundle.dca = build_dca(
                ticker,
                preset,
                &bundle.metrics,
                &bundle.quote,
                &bundle.bars,
                &gua,
            );
        }
        Ok(_) => {
            bundle.error = Some("K 線為空，請稍後再試或換時段。".into());
        }
        Err(e) => {
            let msg = format!("K 線擷取失敗：{}", e);
            bundle.error = Some(match bundle.error {
                Some(prev) => format!("{}\n{}", prev, msg),
                None => msg,
            });
        }
    }
    bundle
}

// ---------------------------------------------------------------------------
// 圖表：X 軸用索引；懸停資料改以 coordinates_formatter 固定顯示於左上方
// （避免滑鼠在最右端時資料被畫面遮擋），台灣慣用紅漲綠跌 K 線
// ---------------------------------------------------------------------------
fn plot_price_with_dates(ui: &mut egui::Ui, bars: &[PriceBar], height: f32) {
    if bars.is_empty() {
        return;
    }
    let dates: Vec<String> = bars.iter().map(|b| b.date.clone()).collect();
    let n = bars.len();
    let price: PlotPoints = bars
        .iter()
        .enumerate()
        .map(|(i, b)| [i as f64, b.close])
        .collect();

    // 也畫一層點便於游標吸附
    let pts: PlotPoints = bars
        .iter()
        .enumerate()
        .map(|(i, b)| [i as f64, b.close])
        .collect();

    let dates_c = dates.clone();
    let bars_c = bars.to_vec();
    let dates_c2 = dates.clone();
    let bars_c2 = bars.to_vec();
    let n2 = n;

    Plot::new("price_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
        .show_x(false)
        .show_y(false)
        .coordinates_formatter(
            Corner::LeftTop,
            CoordinatesFormatter::new(move |val, _bounds| {
                let idx = val.x.round() as isize;
                if idx < 0 || idx as usize >= n2 {
                    return String::new();
                }
                let i = idx as usize;
                let b = &bars_c2[i];
                format!(
                    "{}\n收盤 {:.2}\n開 {:.2} 高 {:.2} 低 {:.2}\n量 {:.2}M",
                    dates_c2[i],
                    b.close,
                    b.open,
                    b.high,
                    b.low,
                    b.volume / 1e6
                )
            }),
        )
        .label_formatter(move |_name, val| {
            let idx = val.x.round() as isize;
            if idx < 0 || idx as usize >= n {
                return String::new();
            }
            let i = idx as usize;
            let b = &bars_c[i];
            format!(
                "{}\n收 {:.2} 開 {:.2}\n高 {:.2} 低 {:.2}",
                dates_c[i], b.close, b.open, b.high, b.low
            )
        })
        .x_axis_formatter(move |mark, _range| {
            let i = mark.value.round() as isize;
            if i < 0 || i as usize >= dates.len() {
                String::new()
            } else {
                let d = &dates[i as usize];
                if dates.len() > 120 {
                    d.get(0..7).unwrap_or(d).to_string()
                } else {
                    d.clone()
                }
            }
        })
        .show(ui, |p| {
            p.line(Line::new(price).width(1.6_f32).name("Close"));
            p.points(
                Points::new(pts)
                    .radius(2.5_f32)
                    .name("點")
                    .color(Color32::from_rgb(40, 100, 180)),
            );
        });
}

/// 台灣慣用紅漲綠跌 K 線圖（BoxPlot 模擬蠟燭：實體 + 影線）
/// 計算簡單移動平均線（從有足夠資料的索引開始）
fn sma_series(closes: &[f64], period: usize) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    if period == 0 || closes.len() < period {
        return out;
    }
    for i in (period - 1)..closes.len() {
        let s: f64 = closes[i + 1 - period..=i].iter().sum::<f64>() / period as f64;
        out.push([i as f64, s]);
    }
    out
}

fn plot_candlestick(ui: &mut egui::Ui, bars: &[PriceBar], height: f32) {
    if bars.is_empty() {
        return;
    }
    let dates: Vec<String> = bars.iter().map(|b| b.date.clone()).collect();
    let n = bars.len();
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let dates_c = dates.clone();
    let bars_c = bars.to_vec();
    let dates_c2 = dates.clone();
    let bars_c2 = bars.to_vec();
    let n2 = n;

    // 紅漲（收 >= 開）、綠跌
    let up_color = Color32::from_rgb(220, 50, 50); // 紅
    let down_color = Color32::from_rgb(30, 160, 80); // 綠
    let mut boxes: Vec<BoxElem> = Vec::with_capacity(bars.len());
    for (i, b) in bars.iter().enumerate() {
        let low = b.low;
        let high = b.high;
        let o = b.open;
        let c = b.close;
        let q1 = o.min(c);
        let q3 = o.max(c);
        let median = (o + c) * 0.5;
        let spread = BoxSpread::new(low, q1, median, q3, high);
        let is_up = c >= o;
        let fill = if is_up { up_color } else { down_color };
        let stroke = egui::Stroke::new(1.0_f32, fill);
        boxes.push(
            BoxElem::new(i as f64, spread)
                .box_width(0.55)
                .whisker_width(0.35)
                .fill(fill)
                .stroke(stroke)
                .name(if is_up { "漲" } else { "跌" }),
        );
    }

    // 台灣常見均線配色（參考多數看盤軟體）
    // MA5  黃、MA10 綠、MA20 粉紫、MA60 藍、MA120 青、MA240 灰白
    let ma5 = sma_series(&closes, 5);
    let ma10 = sma_series(&closes, 10);
    let ma20 = sma_series(&closes, 20);
    let ma60 = sma_series(&closes, 60);
    let ma120 = sma_series(&closes, 120);
    let ma240 = sma_series(&closes, 240);

    let color_ma5 = Color32::from_rgb(240, 200, 40); // 黃
    let color_ma10 = Color32::from_rgb(40, 180, 90); // 綠
    let color_ma20 = Color32::from_rgb(220, 80, 180); // 粉紫
    let color_ma60 = Color32::from_rgb(50, 120, 230); // 藍
    let color_ma120 = Color32::from_rgb(40, 190, 210); // 青
    let color_ma240 = Color32::from_rgb(160, 160, 170); // 灰白

    Plot::new("candle_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
        .show_x(false)
        .show_y(false)
        .legend(Legend::default().position(Corner::RightTop))
        .coordinates_formatter(
            Corner::LeftTop,
            CoordinatesFormatter::new(move |val, _bounds| {
                let idx = val.x.round() as isize;
                if idx < 0 || idx as usize >= n2 {
                    return String::new();
                }
                let i = idx as usize;
                let b = &bars_c2[i];
                let dir = if b.close >= b.open { "紅漲" } else { "綠跌" };
                format!(
                    "{}\n{} 收 {:.2}\n開 {:.2} 高 {:.2} 低 {:.2}\n量 {:.2}M",
                    dates_c2[i],
                    dir,
                    b.close,
                    b.open,
                    b.high,
                    b.low,
                    b.volume / 1e6
                )
            }),
        )
        .label_formatter(move |name, val| {
            let idx = val.x.round() as isize;
            if idx < 0 || idx as usize >= n {
                return String::new();
            }
            let i = idx as usize;
            let b = &bars_c[i];
            if name.starts_with("MA") {
                format!("{}\n{}: {:.2}\n收 {:.2}", dates_c[i], name, val.y, b.close)
            } else {
                format!(
                    "{}\n收 {:.2} 開 {:.2}\n高 {:.2} 低 {:.2}",
                    dates_c[i], b.close, b.open, b.high, b.low
                )
            }
        })
        .x_axis_formatter(move |mark, _range| {
            let i = mark.value.round() as isize;
            if i < 0 || i as usize >= dates.len() {
                String::new()
            } else {
                let d = &dates[i as usize];
                if dates.len() > 120 {
                    d.get(0..7).unwrap_or(d).to_string()
                } else {
                    d.clone()
                }
            }
        })
        .show(ui, |p| {
            // egui_plot 0.29: BoxPlot::new 只接受 boxes，名稱用 .name()
            p.box_plot(BoxPlot::new(boxes).name("K線"));
            // 台灣常見均線（資料不足的週期自動不畫）
            if !ma5.is_empty() {
                p.line(
                    Line::new(PlotPoints::from(ma5))
                        .width(1.4_f32)
                        .name("MA5")
                        .color(color_ma5),
                );
            }
            if !ma10.is_empty() {
                p.line(
                    Line::new(PlotPoints::from(ma10))
                        .width(1.4_f32)
                        .name("MA10")
                        .color(color_ma10),
                );
            }
            if !ma20.is_empty() {
                p.line(
                    Line::new(PlotPoints::from(ma20))
                        .width(1.5_f32)
                        .name("MA20")
                        .color(color_ma20),
                );
            }
            if !ma60.is_empty() {
                p.line(
                    Line::new(PlotPoints::from(ma60))
                        .width(1.5_f32)
                        .name("MA60")
                        .color(color_ma60),
                );
            }
            if !ma120.is_empty() {
                p.line(
                    Line::new(PlotPoints::from(ma120))
                        .width(1.6_f32)
                        .name("MA120")
                        .color(color_ma120),
                );
            }
            if !ma240.is_empty() {
                p.line(
                    Line::new(PlotPoints::from(ma240))
                        .width(1.6_f32)
                        .name("MA240")
                        .color(color_ma240),
                );
            }
        });
}

fn plot_volume_with_dates(ui: &mut egui::Ui, bars: &[PriceBar], height: f32) {
    if bars.is_empty() {
        return;
    }
    let dates: Vec<String> = bars.iter().map(|b| b.date.clone()).collect();
    let n = bars.len();
    // 量柱（顏色由 BarChart 統一；個別漲跌可從 K 線對照）
    let vol_bars: Vec<Bar> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| {
            Bar::new(i as f64, b.volume / 1e6).name(format!("{:.2}M", b.volume / 1e6))
        })
        .collect();
    let dates_c = dates.clone();
    let bars_c = bars.to_vec();
    let dates_c2 = dates.clone();
    let bars_c2 = bars.to_vec();
    let n2 = n;

    Plot::new("vol_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
        .show_x(false)
        .show_y(false)
        .coordinates_formatter(
            Corner::LeftTop,
            CoordinatesFormatter::new(move |val, _bounds| {
                let idx = val.x.round() as isize;
                if idx < 0 || idx as usize >= n2 {
                    return String::new();
                }
                let i = idx as usize;
                format!(
                    "{}\n成交量 {:.2} 百萬股\n收盤 {:.2}",
                    dates_c2[i],
                    bars_c2[i].volume / 1e6,
                    bars_c2[i].close
                )
            }),
        )
        .label_formatter(move |_name, val| {
            let idx = val.x.round() as isize;
            if idx < 0 || idx as usize >= n {
                return String::new();
            }
            let i = idx as usize;
            format!(
                "{}\n量 {:.2}M 收 {:.2}",
                dates_c[i],
                bars_c[i].volume / 1e6,
                bars_c[i].close
            )
        })
        .x_axis_formatter(move |mark, _range| {
            let i = mark.value.round() as isize;
            if i < 0 || i as usize >= dates.len() {
                String::new()
            } else {
                let d = &dates[i as usize];
                if dates.len() > 120 {
                    d.get(0..7).unwrap_or(d).to_string()
                } else {
                    d.clone()
                }
            }
        })
        .show(ui, |p| {
            p.bar_chart(
                BarChart::new(vol_bars)
                    .width(0.7)
                    .name("Vol(M)")
                    .color(Color32::from_rgb(100, 140, 180)),
            );
        });
}

fn plot_sma_with_dates(ui: &mut egui::Ui, bars: &[PriceBar], height: f32) {
    if bars.len() < 20 {
        return;
    }
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let dates: Vec<String> = bars.iter().map(|b| b.date.clone()).collect();
    let n = bars.len();

    let c_pts: PlotPoints = closes
        .iter()
        .enumerate()
        .map(|(i, c)| [i as f64, *c])
        .collect();
    let mut sma_pts = Vec::new();
    for i in 19..closes.len() {
        let s: f64 = closes[i - 19..=i].iter().sum::<f64>() / 20.0;
        sma_pts.push([i as f64, s]);
    }
    let dates_c = dates.clone();
    let closes_c = closes.clone();
    let dates_c2 = dates.clone();
    let closes_c2 = closes.clone();
    let n2 = n;

    Plot::new("sma_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
        .show_x(false)
        .show_y(false)
        .coordinates_formatter(
            Corner::LeftTop,
            CoordinatesFormatter::new(move |val, _bounds| {
                let idx = val.x.round() as isize;
                if idx < 0 || idx as usize >= n2 {
                    return String::new();
                }
                let i = idx as usize;
                format!(
                    "{}\n收盤 {:.2}\n（可對照 SMA20）",
                    dates_c2[i], closes_c2[i]
                )
            }),
        )
        .label_formatter(move |name, val| {
            let idx = val.x.round() as isize;
            if idx < 0 || idx as usize >= n {
                return String::new();
            }
            let i = idx as usize;
            let close = closes_c[i];
            if name == "SMA20" {
                format!("{}\nSMA20 {:.2}\n收盤 {:.2}", dates_c[i], val.y, close)
            } else {
                format!("{}\n收盤 {:.2}", dates_c[i], close)
            }
        })
        .x_axis_formatter(move |mark, _range| {
            let i = mark.value.round() as isize;
            if i < 0 || i as usize >= dates.len() {
                String::new()
            } else {
                let d = &dates[i as usize];
                if dates.len() > 120 {
                    d.get(0..7).unwrap_or(d).to_string()
                } else {
                    d.clone()
                }
            }
        })
        .show(ui, |p| {
            p.line(Line::new(c_pts).width(1.3_f32).name("Close"));
            p.line(
                Line::new(PlotPoints::from(sma_pts))
                    .width(1.3_f32)
                    .name("SMA20")
                    .color(Color32::from_rgb(200, 120, 40)),
            );
        });
}

// ---------------------------------------------------------------------------
/// 依所選時段的 SMA20、股價、支撐、成交量、RSI、K 線曲線做綜合數據分析
fn curve_analysis(bars: &[PriceBar], m: &ComputedMetrics) -> (Vec<String>, Vec<String>) {
    let mut analysis = Vec::new();
    let mut actions = Vec::new();
    if bars.len() < 5 {
        analysis.push("K 線樣本過少，無法進行可靠曲線分析。".into());
        return (analysis, actions);
    }

    let n = bars.len();
    let last = &bars[n - 1];
    let prev = if n >= 2 { Some(&bars[n - 2]) } else { None };
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();

    // —— 1. 股價 vs SMA20 ——
    let sma20 = m.sma20;
    if let Some(s20) = sma20 {
        let dist_pct = (last.close / s20 - 1.0) * 100.0;
        let above = last.close > s20;
        analysis.push(format!(
            "【股價 vs SMA20】最新收盤 {:.2}，SMA20≈{:.2}，距離約 {:+.1}%（{}）。",
            last.close,
            s20,
            dist_pct,
            if above {
                "站上均線"
            } else {
                "跌破／低於均線"
            }
        ));
        // SMA20 斜率（近 5 根）
        if n >= 25 {
            let s_now: f64 = closes[n - 20..n].iter().sum::<f64>() / 20.0;
            let s_prev: f64 = closes[n - 25..n - 5].iter().sum::<f64>() / 20.0;
            let slope_pct = (s_now / s_prev - 1.0) * 100.0;
            analysis.push(format!(
                "SMA20 近端斜率約 {:+.2}%：{}",
                slope_pct,
                if slope_pct > 1.0 {
                    "均線向上，短線動能偏多"
                } else if slope_pct < -1.0 {
                    "均線向下，短線動能偏弱"
                } else {
                    "均線走平，整理為主"
                }
            ));
            if above && slope_pct > 0.5 {
                actions.push(
                    "股價站上且 SMA20 向上：可考慮在回測均線附近分批承接，設停損於均線下方。"
                        .into(),
                );
            } else if !above && slope_pct < -0.5 {
                actions.push(
                    "股價低於且 SMA20 向下：優先觀望或減碼，等待站回均線並放量再評估進場。".into(),
                );
            } else if above && slope_pct < -0.3 {
                actions
                    .push("股價仍在均線上但均線轉弱：宜縮短持倉或降低加碼節奏，嚴防跌破。".into());
            } else if !above && slope_pct > 0.3 {
                actions.push(
                    "均線已轉上但股價尚未站穩：可小比例試探，確認站上並守穩後再加碼。".into(),
                );
            }
        }
    } else {
        analysis.push("【股價 vs SMA20】樣本不足 20 根，無法計算 SMA20。".into());
    }

    // —— 2. 支撐／壓力（區間與近端擺動） ——
    if let (Some(lo), Some(hi)) = (m.low, m.high) {
        let range = hi - lo;
        let pos = if range > 0.0 {
            (last.close - lo) / range
        } else {
            0.5
        };
        analysis.push(format!(
            "【支撐／壓力】所選時段低 {:.2}／高 {:.2}；現價位於區間約 {:.0}% 位置。",
            lo,
            hi,
            pos * 100.0
        ));
        // 近 10～20 根的局部支撐（最低收盤／最低價）
        let look = n.min(20).max(5);
        let recent = &bars[n - look..];
        let local_low = recent.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let local_high = recent
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        analysis.push(format!(
            "近 {} 根局部低 {:.2}／高 {:.2}；現價相對局部低約 {:+.1}%。",
            look,
            local_low,
            local_high,
            if local_low > 0.0 {
                (last.close / local_low - 1.0) * 100.0
            } else {
                0.0
            }
        ));
        if pos < 0.25 {
            actions.push(format!(
                "現價靠近所選時段支撐區（約 {:.2}）：若量縮止跌，可規劃小比例布局；跌破則暫停。",
                lo
            ));
        } else if pos > 0.80 {
            actions.push(format!(
                "現價靠近所選時段壓力區（約 {:.2}）：追高風險高，宜等回檔或有效突破放量再跟。",
                hi
            ));
        } else {
            actions.push(
                "現價位於區間中段：以均線與量能為進出依據，避免在無事件時大幅加減碼。".into(),
            );
        }
    }

    // —— 3. 成交量曲線 ——
    if let Some(vs) = m.volume_vs_avg {
        analysis.push(format!(
            "【成交量】末日量相對區間均量約 {:.0}%：{}",
            vs * 100.0,
            if vs < 0.65 {
                "明顯縮量"
            } else if vs > 1.4 {
                "明顯放量"
            } else {
                "量能大致正常"
            }
        ));
    }
    if n >= 10 {
        let recent_vol: f64 = volumes[n - 5..].iter().sum::<f64>() / 5.0;
        let earlier_vol: f64 = volumes[n - 10..n - 5].iter().sum::<f64>() / 5.0;
        if earlier_vol > 0.0 {
            let vol_chg = (recent_vol / earlier_vol - 1.0) * 100.0;
            analysis.push(format!(
                "近 5 日均量相對前 5 日約 {:+.0}%：{}",
                vol_chg,
                if vol_chg > 30.0 {
                    "量能放大，需分辨突破或出貨"
                } else if vol_chg < -25.0 {
                    "量能萎縮，觀望情緒濃"
                } else {
                    "量能變化不大"
                }
            ));
        }
        // 價漲量增／價跌量增
        if let Some(p) = prev {
            let price_up = last.close > p.close;
            let vol_up = last.volume > p.volume * 1.15;
            if price_up && vol_up {
                analysis.push("末日價漲且放量：短線偏多訊號，仍需看是否突破關鍵壓力。".into());
                actions.push(
                    "價漲量增：若同時站上 SMA20，可偏多操作；設好停損，避免一次重倉。".into(),
                );
            } else if !price_up && vol_up {
                analysis.push("末日價跌且放量：短線偏空訊號，留意支撐是否失守。".into());
                actions.push("價跌量增：優先防守，減碼或觀望；等縮量止跌再考慮回補。".into());
            } else if price_up && !vol_up {
                analysis.push("末日價漲但量能未配合：反彈力道可能不足，宜謹慎。".into());
            }
        }
    }

    // —— 4. RSI ——
    if let Some(rsi) = m.rsi14 {
        analysis.push(format!(
            "【RSI(14)】≈{:.1}：{}",
            rsi,
            if rsi < 30.0 {
                "超賣區，反彈機率上升"
            } else if rsi < 40.0 {
                "偏弱，接近超賣"
            } else if rsi > 70.0 {
                "超買區，回檔風險升高"
            } else if rsi > 60.0 {
                "偏強，接近超買"
            } else {
                "中性區間"
            }
        ));
        if rsi < 32.0 {
            actions.push("RSI 進入超賣：可規劃「觀察性」小部位，嚴格停損；勿一次重押。".into());
        } else if rsi > 72.0 {
            actions.push("RSI 進入超買：不宜追高加碼；已有部位可考慮分批減碼或提高停利。".into());
        }
    }

    // —— 5. K 線型態（近 1～3 根） ——
    analysis.push(format!(
        "【K 線】最新：開 {:.2} 高 {:.2} 低 {:.2} 收 {:.2}（實體 {:.2}）。",
        last.open,
        last.high,
        last.low,
        last.close,
        (last.close - last.open).abs()
    ));
    let body = (last.close - last.open).abs();
    let range = (last.high - last.low).max(1e-9);
    let upper_shadow = last.high - last.close.max(last.open);
    let lower_shadow = last.close.min(last.open) - last.low;
    if body / range < 0.15 && upper_shadow > body * 1.5 && lower_shadow > body * 1.5 {
        analysis.push("近一根近似十字／紡錘：多空猶豫，方向待量能確認。".into());
        actions.push("十字線後宜等下一根方向與量能再決策，避免猜底／猜頂。".into());
    } else if last.close > last.open && lower_shadow > body * 1.8 {
        analysis.push("長下影陽線：低位買盤較積極，短線有止跌意味。".into());
    } else if last.close < last.open && upper_shadow > body * 1.8 {
        analysis.push("長上影陰線：高位賣壓較重，短線追高風險大。".into());
    }
    // 簡單吞沒
    if let Some(p) = prev {
        let bull_engulf = last.close > last.open
            && p.close < p.open
            && last.close >= p.open
            && last.open <= p.close;
        let bear_engulf = last.close < last.open
            && p.close > p.open
            && last.close <= p.open
            && last.open >= p.close;
        if bull_engulf {
            analysis.push("出現陽包陰（看漲吞沒）型態：短線反轉訊號，需量能配合確認。".into());
            actions.push(
                "看漲吞沒：若同時量增且站回 SMA20，可小比例試多；停損放在吞沒低點下。".into(),
            );
        } else if bear_engulf {
            analysis.push("出現陰包陽（看跌吞沒）型態：短線轉弱訊號，需提高警戒。".into());
            actions.push("看跌吞沒：宜減碼或觀望，等待結構重新轉強再進場。".into());
        }
    }
    // 近 5 根高低點結構
    if n >= 6 {
        let recent5 = &bars[n - 5..];
        let hh = recent5.windows(2).all(|w| w[1].high >= w[0].high * 0.998);
        let ll = recent5.windows(2).all(|w| w[1].low <= w[0].low * 1.002);
        let hl = recent5.windows(2).filter(|w| w[1].low > w[0].low).count() >= 3;
        let lh = recent5.windows(2).filter(|w| w[1].high < w[0].high).count() >= 3;
        if hh && hl {
            analysis.push("近 5 根大致抬高高點與低點：短線上升結構較完整。".into());
        } else if ll && lh {
            analysis.push("近 5 根大致降低高點與低點：短線下降結構較明顯。".into());
        } else {
            analysis.push("近 5 根高低點交錯：短線整理／震盪結構。".into());
        }
    }

    // —— 6. 綜合趨勢偏誤 ——
    analysis.push(format!("【綜合趨勢】計算指標判定：{}。", m.trend_bias));
    if m.above_sma20 == Some(true) && m.above_sma50 == Some(true) {
        actions.push(
            "多頭均線排列：趨勢偏多，回檔至 SMA20／50 附近為較佳加碼參考，而非追日間高點。".into(),
        );
    } else if m.above_sma20 == Some(false) && m.above_sma50 == Some(false) {
        actions.push(
            "空頭／弱勢結構：以觀望或輕倉為主，等待站回關鍵均線並放量確認後再提高部位。".into(),
        );
    }

    // 去重並限制建議數量
    actions.sort();
    actions.dedup();
    if actions.len() > 6 {
        actions.truncate(6);
    }
    if actions.is_empty() {
        actions.push(
            "目前訊號混雜：建議以既有部位為主，新增資金採小比例、分批，並嚴格執行停損。白話：訊號不清楚時，最安全的做法是「先不要大動作」，用原本計劃的小金額慢慢買或觀望。".into(),
        );
    }
    // 補充白話總結
    actions.push(
        "白話總提醒：技術指標與 K 線告訴你「現在市場情緒與趨勢大概在哪」，但不能保證未來。真正重要的是：這家公司值不值得長期持有、你買的價格合不合理、以及你能不能在大跌時還堅持紀律。".into(),
    );

    (analysis, actions)
}

/// 詳細判讀：在曲線判讀基礎上，展開趨勢說明、白話解說、投資建議與未來觀察重點
struct DetailReading {
    summary: String,
    trend_detail: Vec<String>,
    plain_explain: Vec<String>,
    invest_advice: Vec<String>,
    watch_points: Vec<String>,
}

fn detailed_reading(ticker: &str, bars: &[PriceBar], m: &ComputedMetrics) -> DetailReading {
    let (curve_notes, curve_actions) = curve_analysis(bars, m);
    let n = bars.len();
    let last_close = m.last_close.or_else(|| bars.last().map(|b| b.close));
    let sma20 = m.sma20;
    let rsi = m.rsi14;
    let ret = m.period_return_pct;
    let mdd = m.max_drawdown_pct;

    // —— 一句話總結 ——
    let bias = m.trend_bias.as_str();
    let pos_desc = match (m.above_sma20, m.above_sma50) {
        (Some(true), Some(true)) => "站上短中期均線，結構偏多",
        (Some(false), Some(false)) => "低於短中期均線，結構偏弱",
        (Some(true), Some(false)) => "短線站上但中期仍弱，屬修復／觀察",
        (Some(false), Some(true)) => "短線回踩但中期均線仍守，屬整理",
        _ => "均線訊號不足或交雜",
    };
    let rsi_desc = match rsi {
        Some(r) if r < 30.0 => "RSI 進入超賣",
        Some(r) if r > 70.0 => "RSI 進入超買",
        Some(r) if r < 45.0 => "RSI 偏弱",
        Some(r) if r > 60.0 => "RSI 偏強",
        _ => "RSI 中性",
    };
    let summary = format!(
        "{} 在所選時段呈現「{}」：{}，{}。以下為更細的曲線判讀與行動框架（僅供研究）。",
        ticker, bias, pos_desc, rsi_desc
    );

    // —— 趨勢詳細說明 ——
    let mut trend_detail: Vec<String> = Vec::new();
    trend_detail.push(format!(
        "樣本：共 {} 根 K 線；最新收盤約 {}。",
        n,
        last_close
            .map(|c| format!("{:.2}", c))
            .unwrap_or_else(|| "-".into())
    ));
    if let Some(r) = ret {
        trend_detail.push(format!(
            "所選時段報酬約 {:+.1}%：{}",
            r,
            if r > 15.0 {
                "漲幅已大，後續更重「守住獲利與節奏」，不宜情緒化追高。"
            } else if r > 0.0 {
                "溫和上漲，較適合用分批與回檔承接，而不是一次重押。"
            } else if r > -12.0 {
                "小幅回檔，若基本面無重大惡化，可視為觀察或輕倉試探區間。"
            } else {
                "回撤較深，優先確認支撐與基本面，避免機械式攤平。"
            }
        ));
    }
    if let Some(d) = mdd {
        trend_detail.push(format!(
            "區間最大回撤約 {:.1}%：波動{}，部位與定額節奏宜與自身風險承受度匹配。",
            d,
            if d < -25.0 {
                "偏大"
            } else if d < -12.0 {
                "中等"
            } else {
                "相對可控"
            }
        ));
    }
    if let (Some(c), Some(s20)) = (last_close, sma20) {
        let dist = (c / s20 - 1.0) * 100.0;
        trend_detail.push(format!(
            "現價相對 SMA20 約 {:+.1}%：{}",
            dist,
            if dist > 5.0 {
                "明顯高於均線，短線有過熱或乖離偏大可能，回檔機率上升。"
            } else if dist > 0.0 {
                "略高於均線，多頭格局下常見的持有／回測承接區。"
            } else if dist > -5.0 {
                "略低於均線，若均線仍向上可等站回確認；若均線走平／向下則偏弱。"
            } else {
                "明顯低於均線，空頭或弱勢結構下不宜急於重倉抄底。"
            }
        ));
    }
    // 併入曲線判讀重點
    for note in curve_notes.iter().take(8) {
        if !trend_detail
            .iter()
            .any(|t| t.contains(note) || note.contains(t))
        {
            trend_detail.push(note.clone());
        }
    }

    // —— 白話解說 ——
    let mut plain: Vec<String> = Vec::new();
    plain.push(
        "把圖表想成「價格走勢 + 平均成本線（SMA20）+ 人氣（量）+ 冷熱（RSI）+ 單日多空（K 線）」。"
            .into(),
    );
    plain.push(
        "SMA20 像短期「共識成本」：價格在上面，多方較有優勢；跌到下面，空方較有優勢。均線向上比較像「趨勢還在」，走平或向下比較像「力道在減」。"
            .into(),
    );
    plain.push(
        "成交量像「參與的人多不多」：上漲時放量，比較像真有人追；上漲卻縮量，比較像反彈力道有限。下跌放量要特別小心是否破位。"
            .into(),
    );
    plain.push(
        "RSI 像溫度計：太高（超買）容易回檔，太低（超賣）容易反彈，但「太低」不代表一定漲，還要看有沒有守住支撐、有沒有量能配合。"
            .into(),
    );
    plain.push(
        "K 線看「當天多空誰贏」：長下影常見於低位有人接，長上影常見於高位有人賣；吞沒型態是較明確的短線轉折訊號，仍建議搭配量能與均線一起看。"
            .into(),
    );
    if m.above_sma20 == Some(true) && m.above_sma50 == Some(true) {
        plain.push(
            "目前短中期均線都站上：白話就是「趨勢偏多頭」，比較適合「回檔買、不要追高」，並預先設好若跌破均線要怎麼做。"
                .into(),
        );
    } else if m.above_sma20 == Some(false) && m.above_sma50 == Some(false) {
        plain.push(
            "目前短中期均線都在下面：白話就是「結構還偏弱」，比較適合「先觀察、小倉試探」，等站回均線並放量再認真加碼。"
                .into(),
        );
    } else {
        plain.push(
            "均線交雜：白話就是「還在整理、方向沒完全談攏」，這時候最忌一次重倉猜方向，用分批與條件式進出較穩。"
                .into(),
        );
    }

    // —— 投資建議（在曲線建議上再整理成可執行框架） ——
    let mut invest: Vec<String> = Vec::new();
    invest.push(
        "部位原則：單筆新倉不建議超過你計畫新增資金的 25–30%；其餘用回檔或站穩後再分批。".into(),
    );
    if m.above_sma20 == Some(true) && m.above_sma50 == Some(true) {
        invest.push(
            "偏多結構：以「回測 SMA20／50 附近」為主要加碼參考，避免在遠離均線、RSI 偏高時一次買足。"
                .into(),
        );
        invest.push(
            "停損參考：若收盤跌破 SMA20 且隔日無法站回，可先減碼；若再失守 SMA50，宜重新評估趨勢是否結束。"
                .into(),
        );
    } else if m.above_sma20 == Some(false) && m.above_sma50 == Some(false) {
        invest.push(
            "偏弱結構：優先保留現金或極輕倉；若要試探，僅用小比例，且必須設定「跌破近期局部低點即停損」。"
                .into(),
        );
        invest.push(
            "轉強條件：收盤站回 SMA20，最好伴隨量能放大，再考慮把試探倉轉為正式分批。".into(),
        );
    } else {
        invest.push(
            "整理結構：以區間高低與均線為邊界操作——靠近支撐且縮量可輕倉，靠近壓力且量增則減碼或觀望。"
                .into(),
        );
    }
    if let Some(r) = rsi {
        if r > 70.0 {
            invest.push(
                "RSI 超買：暫緩「加碼型」買入；已有獲利部位可分批停利，或提高移動停利標準。".into(),
            );
        } else if r < 30.0 {
            invest.push(
                "RSI 超賣：可規劃「觀察性」小部位，但必須有明確停損；不要因為超賣就以為一定反轉。"
                    .into(),
            );
        }
    }
    // 併入曲線行動建議
    for a in curve_actions.iter() {
        if !invest.iter().any(|x| x.contains(a) || a.contains(x)) {
            invest.push(a.clone());
        }
    }
    invest.push(
        "紀律提醒：技術分析只處理「機率與節奏」，無法取代基本面與總體風險；重大財報或事件前後，宜縮小槓桿與新倉。"
            .into(),
    );

    // —— 未來觀察重點 ——
    let mut watch: Vec<String> = Vec::new();
    if let Some(s20) = sma20 {
        watch.push(format!(
            "SMA20（約 {:.2}）能否持續當支撐：站上且不破，偏多節奏可延續；收盤跌破並站不回，宜降倉。"
            , s20
        ));
    }
    if let Some(s50) = m.sma50 {
        watch.push(format!(
            "SMA50（約 {:.2}）方向與價格相對位置：中期結構的重要分界。",
            s50
        ));
    }
    if let (Some(lo), Some(hi)) = (m.low, m.high) {
        watch.push(format!(
            "所選時段低點 {:.2} 與高點 {:.2}：跌破低點需重新評估空方力道；有效突破高點需看是否放量。"
            , lo, hi
        ));
    }
    watch.push(
        "量能：上漲是否伴隨放量、回檔是否縮量。若出現「跌破關鍵價 + 放量」，優先防守。".into(),
    );
    watch.push(
        "RSI：是否從超買回落至中性、或從超賣反彈並站上 50。背離（價新高 RSI 未新高／價新低 RSI 未新低）值得留意。"
            .into(),
    );
    watch.push(
        "K 線轉折：連續長陰、陰包陽、或高位長上影後若無法快速收復，短線轉弱機率升高。".into(),
    );
    watch.push(
        "事件面：財報、指引、產業數據、同業動態。技術轉強但基本面惡化時，應降低對技術訊號的權重。"
            .into(),
    );

    DetailReading {
        summary,
        trend_detail,
        plain_explain: plain,
        invest_advice: invest,
        watch_points: watch,
    }
}

// ---------------------------------------------------------------------------
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Fetch,
    Charts,
    Detail, // 詳細判讀（介於趨勢圖表與計算指標之間）
    Metrics,
    Pro,
    Advice,
    Dca,
    Quarterly,
    Hexagram,
    Sources, // 公開文件與投資評估連結
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Fetch => "時段與擷取",
            Tab::Charts => "趨勢圖表",
            Tab::Detail => "詳細判讀",
            Tab::Metrics => "計算指標",
            Tab::Pro => "專業面分析",
            Tab::Advice => "客觀建議",
            Tab::Dca => "定期定額分析",
            Tab::Quarterly => "各季出手建議",
            Tab::Hexagram => "卦象框架",
            Tab::Sources => "公開文件連結",
        }
    }
}

struct App {
    tab: Tab,
    text_scale: f32,
    market: Market,
    ticker: String,
    hot_index: usize,
    custom_ticker: String,
    preset: PeriodPreset,
    fetching: bool,
    bundle: Option<AnalysisBundle>,
    status: String,
}

impl Default for App {
    fn default() -> Self {
        Self {
            tab: Tab::Fetch,
            text_scale: 1.0,
            market: Market::US,
            ticker: "GOOG".into(),
            hot_index: 0,
            custom_ticker: String::new(),
            preset: PeriodPreset::M6,
            fetching: false,
            bundle: None,
            status: "請選擇美股或台股、熱門股或自填代號後擷取分析".into(),
        }
    }
}

impl App {
    fn hot_list(&self) -> &'static [(&'static str, &'static str)] {
        match self.market {
            Market::US => US_HOT10,
            Market::TW => TW_HOT10,
        }
    }

    fn apply_hot_selection(&mut self) {
        let list = self.hot_list();
        if self.hot_index < list.len() {
            self.ticker = list[self.hot_index].0.to_string();
        }
    }

    fn s(&self, b: f32) -> f32 {
        (b * self.text_scale).clamp(10.0, 34.0)
    }
    fn h(&self, ui: &mut egui::Ui, t: &str) {
        ui.label(
            RichText::new(t)
                .size(self.s(20.0))
                .strong()
                .color(Color32::from_rgb(25, 55, 90)),
        );
    }
    fn sub(&self, ui: &mut egui::Ui, t: &str) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(t)
                .size(self.s(15.0))
                .strong()
                .color(Color32::from_rgb(40, 80, 120)),
        );
    }
    fn body(&self, ui: &mut egui::Ui, t: &str) {
        ui.label(RichText::new(t).size(self.s(13.5)));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
        let ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
        if scroll != 0.0 {
            let f = if ctrl { 0.08 } else { 0.03 };
            self.text_scale = if scroll > 0.0 {
                (self.text_scale + f).min(2.2)
            } else {
                (self.text_scale - f).max(0.7)
            };
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)) {
            self.text_scale = (self.text_scale + 0.1).min(2.2);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Minus)) {
            self.text_scale = (self.text_scale - 0.1).max(0.7);
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("美股／台股分析套件 · 熱門股＋自選代號")
                        .size(self.s(16.0))
                        .strong(),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!("字級 {:.0}%", self.text_scale * 100.0))
                        .size(self.s(12.0))
                        .color(Color32::GRAY),
                );
                if ui.button("重置字級").clicked() {
                    self.text_scale = 1.0;
                }
            });
        });

        egui::TopBottomPanel::bottom("bot").show(ctx, |ui| {
            ui.label(
                RichText::new(&self.status)
                    .size(self.s(12.0))
                    .color(Color32::GRAY),
            );
        });

        egui::SidePanel::left("side")
            .default_width(155.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("畫面").size(self.s(14.0)).strong());
                ui.separator();
                for t in [
                    Tab::Fetch,
                    Tab::Charts,
                    Tab::Detail,
                    Tab::Metrics,
                    Tab::Pro,
                    Tab::Advice,
                    Tab::Dca,
                    Tab::Quarterly,
                    Tab::Hexagram,
                    Tab::Sources,
                ] {
                    if ui
                        .selectable_label(
                            self.tab == t,
                            RichText::new(t.label()).size(self.s(13.0)),
                        )
                        .clicked()
                    {
                        self.tab = t;
                    }
                }
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    match self.tab {
                        Tab::Fetch => self.ui_fetch(ui),
                        Tab::Charts => self.ui_charts(ui),
                        Tab::Detail => self.ui_detail(ui),
                        Tab::Metrics => self.ui_metrics(ui),
                        Tab::Pro => self.ui_pro(ui),
                        Tab::Advice => self.ui_advice(ui),
                        Tab::Dca => self.ui_dca(ui),
                        Tab::Quarterly => self.ui_quarterly(ui),
                        Tab::Hexagram => self.ui_hex(ui),
                        Tab::Sources => self.ui_sources(ui),
                    }
                    ui.add_space(28.0);
                });
        });
    }
}

impl App {
    fn ui_fetch(&mut self, ui: &mut egui::Ui) {
        self.h(ui, "市場分頁 · 熱門股 · 自選代號 · 時段擷取");
        self.body(
            ui,
            "數據來自 Yahoo Finance 公開 API。台股請用「數字.TW」（選熱門股會自動帶入）；亦可在下方自填代號。",
        );

        // 美股 / 台股 分頁
        self.sub(ui, "市場");
        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    self.market == Market::US,
                    RichText::new("  美股 US  ").size(self.s(14.0)),
                )
                .clicked()
            {
                self.market = Market::US;
                self.hot_index = 0;
                self.apply_hot_selection();
                self.custom_ticker.clear();
            }
            if ui
                .selectable_label(
                    self.market == Market::TW,
                    RichText::new("  台股 TW  ").size(self.s(14.0)),
                )
                .clicked()
            {
                self.market = Market::TW;
                self.hot_index = 0;
                self.apply_hot_selection();
                self.custom_ticker.clear();
            }
        });

        // 前幾大熱門下拉
        let hot_title = format!("{}前幾大熱門股（下拉選）", self.market.label());
        self.sub(ui, &hot_title);
        let list = self.hot_list();
        let selected_text = list
            .get(self.hot_index)
            .map(|(c, n)| format!("{} — {}", c, n))
            .unwrap_or_else(|| self.ticker.clone());
        egui::ComboBox::from_id_salt("hot10")
            .selected_text(selected_text)
            .width(280.0)
            .show_ui(ui, |ui| {
                for (i, (code, name)) in list.iter().enumerate() {
                    if ui
                        .selectable_label(self.hot_index == i, format!("{} — {}", code, name))
                        .clicked()
                    {
                        self.hot_index = i;
                        self.ticker = code.to_string();
                        self.custom_ticker.clear();
                    }
                }
            });

        // 自填代號
        self.sub(ui, "或自行填入代號");
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if self.market == Market::TW {
                    "台股代號（例 2330 或 2330.TW）"
                } else {
                    "美股代號（例 AAPL）"
                })
                .size(self.s(12.5)),
            );
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.custom_ticker)
                    .desired_width(140.0)
                    .hint_text(if self.market == Market::TW {
                        "2330"
                    } else {
                        "AAPL"
                    }),
            );
            if ui.button("套用自填代號").clicked() {
                let n = normalize_ticker(&self.custom_ticker, self.market);
                if !n.is_empty() {
                    self.ticker = n;
                }
            }
        });
        self.body(ui, &format!("目前分析代號：{}", self.ticker));

        self.sub(ui, "分析時段");
        ui.horizontal_wrapped(|ui| {
            for p in [
                PeriodPreset::M1,
                PeriodPreset::M3,
                PeriodPreset::M6,
                PeriodPreset::Y1,
                PeriodPreset::Y2,
                PeriodPreset::Y5,
            ] {
                if ui.selectable_label(self.preset == p, p.label()).clicked() {
                    self.preset = p;
                }
            }
        });

        ui.add_space(8.0);
        if ui
            .add_enabled(
                !self.fetching,
                egui::Button::new(RichText::new("  擷取並分析  ").size(self.s(15.0)).strong()),
            )
            .clicked()
        {
            self.fetching = true;
            // 若自填框有內容且與目前不同，優先自填
            if !self.custom_ticker.trim().is_empty() {
                let n = normalize_ticker(&self.custom_ticker, self.market);
                if !n.is_empty() {
                    self.ticker = n;
                }
            }
            let ticker = normalize_ticker(&self.ticker, self.market);
            self.ticker = ticker.clone();
            self.status = format!(
                "擷取中 {}（{}／{}）…",
                ticker,
                self.market.label(),
                self.preset.label()
            );
            let bundle = run_fetch(&ticker, self.preset, self.market);
            self.status = if let Some(ref e) = bundle.error {
                format!("完成（警告）：{}", e.chars().take(100).collect::<String>())
            } else {
                format!(
                    "完成｜{}｜{} 筆｜{}",
                    ticker,
                    bundle.bars.len(),
                    bundle.fetched_at
                )
            };
            self.bundle = Some(bundle);
            self.fetching = false;
            self.tab = Tab::Charts;
        }

        if let Some(ref b) = self.bundle {
            ui.add_space(10.0);
            self.sub(ui, "最近擷取");
            self.body(
                ui,
                &format!(
                    "{}｜{}｜{}｜{} 筆",
                    b.fetched_at,
                    self.market.label(),
                    b.quote.name,
                    b.bars.len()
                ),
            );
            if let Some(p) = b.quote.price {
                self.body(ui, &format!("現價 {:.2}", p));
            }
            if let Some(ref e) = b.error {
                ui.colored_label(Color32::from_rgb(180, 60, 60), e);
            }
        }
    }

    fn ui_charts(&self, ui: &mut egui::Ui) {
        self.h(ui, "趨勢圖表");
        self.body(
            ui,
            "X 軸為年月日。滑鼠移到曲線／K 線上時，詳細資料固定顯示在左上方（避免點選最右邊時被畫面遮住）。台灣慣用：紅漲、綠跌。K 線圖同時疊加常見均線：MA5（黃）、MA10（綠）、MA20（粉紫）、MA60（藍）、MA120（青）、MA240（灰），資料不足的週期自動不顯示。",
        );
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先擷取數據。");
            return;
        };
        if b.bars.is_empty() {
            self.body(ui, "無 K 線。");
            return;
        }
        self.sub(ui, "K 線圖（紅漲綠跌）＋均線");
        plot_candlestick(ui, &b.bars, 280.0);
        self.sub(ui, "收盤價曲線");
        plot_price_with_dates(ui, &b.bars, 200.0);
        self.sub(ui, "成交量（百萬股，紅漲綠跌）");
        plot_volume_with_dates(ui, &b.bars, 120.0);
        if b.bars.len() >= 20 {
            self.sub(ui, "收盤 vs SMA20");
            plot_sma_with_dates(ui, &b.bars, 180.0);
        }
        if let (Some(lo), Some(hi)) = (b.metrics.low, b.metrics.high) {
            self.body(ui, &format!("區間最低 {:.2} ／ 最高 {:.2}", lo, hi));
        }

        // —— 數據分析（依所選時段曲線） ——
        ui.add_space(10.0);
        self.h(ui, "數據分析");
        self.body(
            ui,
            "依所選時段之股價、SMA20、支撐／壓力、成交量、RSI 與 K 線綜合判讀，並給出行動建議。除了股市常用術語外，也盡量用白話說明「這代表什麼、一般投資者可以怎麼理解」。僅供研究，不構成投資建議。",
        );
        let (analysis, actions) = curve_analysis(&b.bars, &b.metrics);
        self.sub(ui, "曲線判讀");
        for (i, a) in analysis.iter().enumerate() {
            self.body(ui, &format!("{}. {}", i + 1, a));
        }
        self.sub(ui, "分析後行動建議");
        for (i, a) in actions.iter().enumerate() {
            ui.label(
                RichText::new(format!("{}. {}", i + 1, a))
                    .size(self.s(13.5))
                    .color(Color32::from_rgb(20, 80, 50)),
            );
        }
        self.body(
            ui,
            "更完整的趨勢說明、白話解說、投資建議與未來觀察重點，請切換至「詳細判讀」頁。",
        );
    }

    fn ui_detail(&self, ui: &mut egui::Ui) {
        self.h(ui, "詳細判讀");
        self.body(
            ui,
            "本頁以「趨勢圖表」下方的數據分析與曲線判讀為基礎，展開更細的趨勢說明、白話解說、投資建議與未來觀察重點。依所選時段與個股即時計算，僅供研究教育，不構成投資建議。",
        );
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先在「時段與擷取」執行分析。");
            return;
        };
        if b.bars.is_empty() {
            self.body(ui, "無 K 線資料，無法判讀。");
            return;
        }

        let d = detailed_reading(&self.ticker, &b.bars, &b.metrics);

        self.sub(ui, "一句話總結");
        ui.label(
            RichText::new(&d.summary)
                .size(self.s(14.5))
                .strong()
                .color(Color32::from_rgb(30, 70, 110)),
        );
        ui.add_space(6.0);

        self.sub(ui, "趨勢詳細說明");
        for (i, t) in d.trend_detail.iter().enumerate() {
            self.body(ui, &format!("{}. {}", i + 1, t));
        }
        ui.add_space(4.0);

        self.sub(ui, "白話解說");
        for (i, t) in d.plain_explain.iter().enumerate() {
            self.body(ui, &format!("{}. {}", i + 1, t));
        }
        ui.add_space(4.0);

        self.sub(ui, "投資建議");
        for (i, t) in d.invest_advice.iter().enumerate() {
            ui.label(
                RichText::new(format!("{}. {}", i + 1, t))
                    .size(self.s(13.5))
                    .color(Color32::from_rgb(20, 90, 50)),
            );
        }
        ui.add_space(4.0);

        self.sub(ui, "未來觀察重點");
        for (i, t) in d.watch_points.iter().enumerate() {
            ui.label(
                RichText::new(format!("{}. {}", i + 1, t))
                    .size(self.s(13.5))
                    .color(Color32::from_rgb(90, 60, 20)),
            );
        }
        ui.add_space(8.0);
        self.body(
            ui,
            "提醒：以上依所選時段曲線推導，換時段或換標的後請重新擷取；重大事件前後宜降低新倉比例並重估。",
        );
    }

    fn ui_metrics(&self, ui: &mut egui::Ui) {
        self.h(ui, "計算指標");
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先擷取。");
            return;
        };
        let m = &b.metrics;
        let q = &b.quote;
        self.sub(ui, "報價");
        egui::Grid::new("q").striped(true).show(ui, |ui| {
            for (k, v) in [
                ("名稱", q.name.clone()),
                (
                    "現價",
                    q.price.map(|x| format!("{:.2}", x)).unwrap_or("-".into()),
                ),
                (
                    "前收",
                    q.prev_close
                        .map(|x| format!("{:.2}", x))
                        .unwrap_or("-".into()),
                ),
                (
                    "市值",
                    q.market_cap
                        .map(|x| format!("{:.2}T", x / 1e12))
                        .unwrap_or("-".into()),
                ),
                (
                    "本益比",
                    q.pe.map(|x| format!("{:.2}", x)).unwrap_or("-".into()),
                ),
                (
                    "EPS",
                    q.eps.map(|x| format!("{:.2}", x)).unwrap_or("-".into()),
                ),
                (
                    "成交量",
                    q.volume
                        .map(|x| format!("{:.2}M", x / 1e6))
                        .unwrap_or("-".into()),
                ),
                (
                    "平均量",
                    q.avg_volume
                        .map(|x| format!("{:.2}M", x / 1e6))
                        .unwrap_or("-".into()),
                ),
                (
                    "52週高／低",
                    format!(
                        "{:.2} / {:.2}",
                        q.fifty_two_high.unwrap_or(0.0),
                        q.fifty_two_low.unwrap_or(0.0)
                    ),
                ),
            ] {
                ui.label(RichText::new(k).size(self.s(13.0)));
                ui.label(RichText::new(v).size(self.s(13.0)));
                ui.end_row();
            }
        });
        self.sub(ui, "區間統計");
        egui::Grid::new("m").striped(true).show(ui, |ui| {
            for (k, v) in [
                (
                    "區間報酬 %",
                    m.period_return_pct
                        .map(|x| format!("{:+.2}", x))
                        .unwrap_or("-".into()),
                ),
                (
                    "最大回撤 %",
                    m.max_drawdown_pct
                        .map(|x| format!("{:.2}", x))
                        .unwrap_or("-".into()),
                ),
                (
                    "年化波動 %",
                    m.volatility_ann_pct
                        .map(|x| format!("{:.2}", x))
                        .unwrap_or("-".into()),
                ),
                (
                    "RSI(14)",
                    m.rsi14.map(|x| format!("{:.2}", x)).unwrap_or("-".into()),
                ),
                (
                    "SMA20／50／200",
                    format!(
                        "{:.2} / {:.2} / {}",
                        m.sma20.unwrap_or(0.0),
                        m.sma50.unwrap_or(0.0),
                        m.sma200.map(|x| format!("{:.2}", x)).unwrap_or("-".into())
                    ),
                ),
                ("趨勢偏向", m.trend_bias.clone()),
                (
                    "區間均量",
                    m.avg_volume_period
                        .map(|x| format!("{:.2}M", x / 1e6))
                        .unwrap_or("-".into()),
                ),
                (
                    "末日成交量",
                    m.last_volume
                        .map(|x| format!("{:.2}M", x / 1e6))
                        .unwrap_or("-".into()),
                ),
            ] {
                ui.label(RichText::new(k).size(self.s(13.0)));
                ui.label(RichText::new(v).size(self.s(13.0)));
                ui.end_row();
            }
        });
    }

    fn ui_pro(&self, ui: &mut egui::Ui) {
        self.h(ui, "專業面分析（行家視角）");
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先擷取。");
            return;
        };
        for (i, n) in b.pro_notes.iter().enumerate() {
            self.body(ui, &format!("{}. {}", i + 1, n));
        }
        self.sub(ui, "操作紀律（通用）");
        self.body(
            ui,
            "• 趨勢跟隨：空頭排列下只做觀察單，多頭排列才提高倉位上限。",
        );
        self.body(
            ui,
            "• 價量：突破關鍵壓力需放量；跌破支撐放量則減碼優先於攤平。",
        );
        self.body(
            ui,
            "• 財報窗口：重大財報前控制敞口；財報後依 FCF／Cloud 利潤再決策。",
        );
        self.body(
            ui,
            "• 風險預算：單一個股新增資金分批，預留 20% 以上彈性資金。",
        );
    }

    fn ui_advice(&self, ui: &mut egui::Ui) {
        self.h(ui, "客觀建議");
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先擷取。");
            return;
        };
        self.sub(ui, "依數據");
        for (i, s) in b.suggestions.iter().enumerate() {
            self.body(ui, &format!("{}. {}", i + 1, s));
        }
        self.sub(ui, "風險");
        for (i, r) in b.risks.iter().enumerate() {
            ui.colored_label(
                Color32::from_rgb(170, 50, 50),
                RichText::new(format!("{}. {}", i + 1, r)).size(self.s(13.0)),
            );
        }
        self.sub(ui, "價位框架（觀察用）");
        if let Some(ref b) = self.bundle {
            if let (Some(lo), Some(hi), Some(last)) =
                (b.metrics.low, b.metrics.high, b.metrics.last_close)
            {
                self.body(ui, &format!(
                    "本所選時段低 {:.2}／高 {:.2}／最新 {:.2}；建議以 SMA20／50 與區間高低作為觀察，非預測目標價。",
                    lo, hi, last
                ));
            }
        }
    }

    fn ui_dca(&self, ui: &mut egui::Ui) {
        self.h(ui, "定期定額（DCA）分析與建議");
        self.body(
            ui,
            "以下完全依「你所選時間區間與個股」擷取到的價量、計算指標，以及即時卜卦之卦象／變卦推導，並說明結論與原因。非投資保證。",
        );
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先在「時段與擷取」執行分析。");
            return;
        };
        let d = &b.dca;
        self.sub(ui, "總結結論");
        ui.label(
            RichText::new(&d.verdict)
                .size(self.s(16.0))
                .strong()
                .color(Color32::from_rgb(20, 90, 60)),
        );
        self.body(ui, &d.suitability);
        self.body(ui, &d.pace);

        self.sub(ui, "分析結果（數據＋卦象依據）");
        for (i, f) in d.findings.iter().enumerate() {
            self.body(ui, &format!("{}. {}", i + 1, f));
        }

        self.sub(ui, "具體建議與原因");
        for (i, (rec, reason)) in d.recommendations.iter().enumerate() {
            ui.label(
                RichText::new(format!("{}. 建議：{}", i + 1, rec))
                    .size(self.s(13.5))
                    .strong(),
            );
            ui.label(
                RichText::new(format!("   原因：{}", reason))
                    .size(self.s(13.0))
                    .color(Color32::from_rgb(60, 60, 60)),
            );
            ui.add_space(4.0);
        }

        self.sub(ui, "金額示意");
        self.body(ui, &d.example_note);
        self.body(
            ui,
            "以本頁總評決定是全額、減額或暫緩啟動；「各季出手建議」頁決定是否在特定季提高／暫停。卦象節奏僅作紀律框架。",
        );
    }

    fn ui_quarterly(&self, ui: &mut egui::Ui) {
        self.h(ui, "未來各季段出手建議");
        self.body(
            ui,
            "依目前擷取結果之趨勢／RSI／均線，以及所選時段與個股之即時卜卦（本卦→之卦）動態生成。非保證報酬，須每季重估。",
        );
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先擷取數據以生成各季建議。");
            return;
        };
        for q in &b.quarterly {
            self.sub(ui, &format!("{}｜立場：{}", q.quarter, q.stance));
            ui.label(RichText::new("行動").size(self.s(13.0)).strong());
            for a in &q.actions {
                self.body(ui, &format!("• {}", a));
            }
            ui.label(RichText::new("觀察").size(self.s(13.0)).strong());
            for w in &q.watch {
                self.body(ui, &format!("• {}", w));
            }
            ui.add_space(6.0);
        }
        self.sub(ui, "新增資金示意配置（可調）");
        self.body(
            ui,
            "Q4 觀察／試探 15–25% → Q1 趨勢確認 30–35% → Q2 進展 20–30% → 保留 20%+ 彈性。",
        );
        self.body(ui, "若關鍵支撐失守或現金流／基本面惡化：暫停後續批次，不機械加碼。對齊卦象「有信而後進、有盛而知止」。");
    }

    fn ui_hex(&self, ui: &mut egui::Ui) {
        self.h(ui, "卦象框架（依所選時段與個股即時卜卦）");
        self.body(
            ui,
            "本框架實際納入易經 64 卦名稱與主題，以及六爻位置（初爻～上爻）的一般含義（位置 × 卦象可對應 384 爻組合的詮釋方式）。每次擷取數據時，以梅花易數變體——「股票代號字元碼＋分析時段序數＋當下年月日與時辰」——起卦，得到本卦、動爻與之卦，再結合均線／RSI 等技術指標給出節奏建議。",
        );
        self.body(
            ui,
            "白話說明：這不是在預測明天會漲或會跌，而是幫你建立「今天適合用什麼心態與節奏」的提醒。例如本卦偏累積，就提醒自己用定額慢慢買；之卦偏知止，就提醒漲多了要記得再平衡。真正決定長期報酬的，仍是公司質量、買入價格與持有紀律。",
        );
        if let Some(ref b) = self.bundle {
            for h in &b.hexagram_notes {
                self.body(ui, &format!("• {}", h));
            }
        } else {
            self.body(
                ui,
                "請先執行「時段與擷取」，將依所選時段與個股即時起卦，並顯示本卦／動爻／之卦的詳細說明與白話解讀。",
            );
        }
        self.sub(ui, "原則（給一般投資者）");
        self.body(
            ui,
            "有信而後進：先確認公司有沒有持續賺錢的能力、趨勢有沒有站穩，再考慮加碼。有據而後守：用事先訂好的停損或再平衡規則，而不是情緒。有盛而知止：漲多了記得減一點或轉成更穩的配置。卦象只是節奏框架，絕不是投資建議。",
        );
    }

    fn ui_sources(&self, ui: &mut egui::Ui) {
        self.h(ui, "公開文件與投資評估連結");
        self.body(
            ui,
            "選定個股後，以下為可點擊連結（藍色文字）。點擊後會以您電腦預設的瀏覽器開啟對應網頁，可直接閱讀或下載公開文件。建議優先閱讀最新年報／季報、現金流量表、重大訊息與法說會資料。僅供研究教育。",
        );

        let ticker = self.ticker.trim().to_uppercase();
        if ticker.is_empty() {
            self.body(ui, "請先在「時段與擷取」選擇或輸入代號後再查看本頁。");
            return;
        }

        // 顯示目前標的
        let name = self
            .bundle
            .as_ref()
            .map(|b| b.quote.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| ticker.clone());
        self.sub(ui, &format!("目前標的：{}（{}）｜市場：{}", ticker, name, self.market.label()));

        // 可點擊連結：使用 egui::hyperlink_to，點擊後由作業系統以預設瀏覽器開啟
        let show_link = |ui: &mut egui::Ui, title: &str, url: &str| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("• ").size(self.s(13.0)));
                // 標題可點擊開啟
                ui.hyperlink_to(
                    RichText::new(title)
                        .size(self.s(13.5))
                        .color(Color32::from_rgb(20, 80, 160))
                        .strong(),
                    url,
                );
            });
            // 完整 URL 也可點擊（方便確認或右鍵複製）
            ui.horizontal_wrapped(|ui| {
                ui.add_space(16.0);
                ui.hyperlink_to(
                    RichText::new(url)
                        .size(self.s(11.5))
                        .color(Color32::from_rgb(70, 110, 170)),
                    url,
                );
            });
            ui.add_space(3.0);
        };

        match self.market {
            Market::US => {
                self.sub(ui, "一、Yahoo Finance（快速概覽與財務數據）");
                show_link(ui, "公司總覽", &format!("https://finance.yahoo.com/quote/{}", ticker));
                show_link(ui, "損益表／資產負債表／現金流量（Financials）", &format!("https://finance.yahoo.com/quote/{}/financials", ticker));
                show_link(ui, "分析師預估與成長（Analysis）", &format!("https://finance.yahoo.com/quote/{}/analysis", ticker));
                show_link(ui, "機構持股與內部人（Holders）", &format!("https://finance.yahoo.com/quote/{}/holders", ticker));
                show_link(ui, "公司簡介與產業（Profile）", &format!("https://finance.yahoo.com/quote/{}/profile", ticker));
                show_link(ui, "關鍵統計與估值指標（Key Statistics）", &format!("https://finance.yahoo.com/quote/{}/key-statistics", ticker));

                self.sub(ui, "二、SEC EDGAR（美國證交會正式申報文件，最權威）");
                show_link(
                    ui,
                    "公司全部申報文件搜尋（建議從這裡找最新 10-K／10-Q／8-K）",
                    &format!(
                        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={}&type=&dateb=&owner=include&count=40",
                        ticker
                    ),
                );
                show_link(
                    ui,
                    "最新年度報告 10-K（年報）",
                    &format!(
                        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={}&type=10-K&dateb=&owner=include&count=10",
                        ticker
                    ),
                );
                show_link(
                    ui,
                    "最新季報 10-Q",
                    &format!(
                        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={}&type=10-Q&dateb=&owner=include&count=10",
                        ticker
                    ),
                );
                show_link(
                    ui,
                    "重大事件 8-K（即時重大訊息）",
                    &format!(
                        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={}&type=8-K&dateb=&owner=include&count=20",
                        ticker
                    ),
                );
                show_link(
                    ui,
                    "委託書 DEF 14A（股東會／高管薪酬／公司治理）",
                    &format!(
                        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&CIK={}&type=DEF+14A&dateb=&owner=include&count=10",
                        ticker
                    ),
                );
                show_link(ui, "SEC EDGAR 全文搜尋首頁", "https://www.sec.gov/edgar/search/");

                self.sub(ui, "三、其他公開量化／基本面來源（輔助）");
                show_link(ui, "Macrotrends（長期財務趨勢圖，方便看歷史成長與 ROIC）", &format!("https://www.macrotrends.net/stocks/charts/{}/{}", ticker.to_lowercase(), ticker.to_lowercase()));
                show_link(ui, "公司官方 Investor Relations（通常可從 Yahoo Profile 或 Google「{ticker} investor relations」找到）", &format!("https://www.google.com/search?q={}+investor+relations", ticker));

                self.sub(ui, "四、評估可投資性時建議優先閱讀順序");
                self.body(ui, "1. 最新 10-K（年報）→ 商業模式、風險因素、現金流、競爭與護城河描述");
                self.body(ui, "2. 最近幾季 10-Q + 最新 8-K → 近期營運變化與重大事件");
                self.body(ui, "3. 現金流量表與自由現金流趨勢（Yahoo Financials 或 10-K）");
                self.body(ui, "4. 機構持股變化與內部人交易（Holders）");
                self.body(ui, "5. 估值是否合理（PE、PS、FCF yield 相對成長）");
            }
            Market::TW => {
                // 台股代號通常為純數字 + .TW
                let code = ticker
                    .trim_end_matches(".TW")
                    .trim_end_matches(".TWO")
                    .to_string();
                let code = if code.is_empty() { ticker.clone() } else { code };

                self.sub(ui, "一、公開資訊觀測站（MOPS，台灣最權威公開資訊）");
                show_link(
                    ui,
                    "公司基本資料與最新公告入口（輸入代號後查詢）",
                    "https://mops.twse.com.tw/mops/web/t05st03",
                );
                show_link(
                    ui,
                    "財務報表（資產負債表／綜合損益／現金流量）查詢入口",
                    "https://mops.twse.com.tw/mops/web/t163sb15",
                );
                show_link(
                    ui,
                    "每月營業收入（營收）",
                    "https://mops.twse.com.tw/mops/web/t05st10_ifrs",
                );
                show_link(
                    ui,
                    "重大訊息／即時重大訊息",
                    "https://mops.twse.com.tw/mops/web/t05st01",
                );
                show_link(
                    ui,
                    "股東會相關資料（年報、議事手冊、股東會議案）",
                    "https://mops.twse.com.tw/mops/web/t05st09_1",
                );
                show_link(
                    ui,
                    "法人說明會（法說會）相關資料",
                    "https://mops.twse.com.tw/mops/web/t100sb07_1",
                );
                show_link(
                    ui,
                    "公開資訊觀測站首頁（可直接輸入代號查詢）",
                    "https://mops.twse.com.tw/mops/web/index",
                );
                self.body(
                    ui,
                    &format!(
                        "提示：進入上述頁面後，於「公司代號」欄位輸入「{}」即可查詢該公司最新公開文件。",
                        code
                    ),
                );

                self.sub(ui, "二、台灣證券交易所與其他");
                show_link(
                    ui,
                    "證交所個股日成交資訊（歷史量價）",
                    &format!("https://www.twse.com.tw/zh/trading/historical/stock-day.html?stockNo={}", code),
                );
                show_link(
                    ui,
                    "Yahoo 台股頁面（快速財務與新聞）",
                    &format!("https://tw.stock.yahoo.com/quote/{}", ticker),
                );
                show_link(
                    ui,
                    "Yahoo Finance 國際版（同一代號）",
                    &format!("https://finance.yahoo.com/quote/{}", ticker),
                );

                self.sub(ui, "三、評估可投資性時建議優先閱讀順序（台股）");
                self.body(ui, "1. 最新年報與最近季報（綜合損益、現金流量、資產負債）");
                self.body(ui, "2. 每月營收與法說會簡報／逐字稿（了解管理層對未來展望）");
                self.body(ui, "3. 重大訊息（是否有重大投資、訴訟、客戶集中、產能變化）");
                self.body(ui, "4. 股東會年報中的「風險事項」與「未來展望」章節");
                self.body(ui, "5. 產業地位、客戶結構、毛利率與 ROE／ROIC 長期趨勢");
                self.body(ui, "6. 注意匯率、外資持股變化與單一產業（半導體）集中風險");
            }
        }

        // 本程式擷取時使用的來源
        if let Some(ref b) = self.bundle {
            if !b.source_urls.is_empty() {
                self.sub(ui, "本程式本次分析實際使用的來源");
                for (n, u) in &b.source_urls {
                    show_link(ui, n, u);
                }
            }
        }

        ui.add_space(10.0);
        ui.colored_label(
            Color32::from_rgb(120, 40, 40),
            RichText::new("重要聲明：以上連結僅方便研究，不構成投資建議。正式決策請以公司最新正式申報文件為準，並自行承擔風險。")
                .size(self.s(12.5)),
        );
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1300.0, 880.0])
            .with_min_inner_size([920.0, 620.0])
            .with_title("美股／台股分析套件｜熱門股＋自選"),
        ..Default::default()
    };
    eframe::run_native(
        "stock_analysis_gui",
        options,
        Box::new(|cc| {
            load_chinese_font(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(App::default()))
        }),
    )
}
