//! 美股／台股公開數據分析 GUI（架構延續 GOOG 中孚→晉分析套件）
//! - 美股／台股分頁；前十大熱門股下拉選單；可自填代號
//! - 可選分析時段、Yahoo 公開數據擷取、指標計算與圖表
//! - 圖表 X 軸年月日；滑鼠懸停顯示該日股價／成交量
//! - 專業面、定期定額、各季建議；GOOG 另附卦象框架
//! 僅供研究教育，不構成投資建議。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use chrono::Utc;
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, RichText, ScrollArea};
use egui_plot::{Bar, BarChart, Line, Plot, PlotPoints, Points};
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

/// 美股前十大熱門參考清單（可下拉選）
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
    ("NFLX", "Netflix"),
];

/// 台股前十大熱門參考清單（Yahoo 代號需 .TW）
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

fn build_analysis(m: &ComputedMetrics, q: &QuoteInfo) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>, Vec<QuarterlyAdvice>) {
    let mut sug = Vec::new();
    let mut risks = Vec::new();
    let mut hex = Vec::new();
    let mut pro = Vec::new();

    // —— 客觀建議 ——
    if let Some(r) = m.period_return_pct {
        if r > 15.0 {
            sug.push(format!("區間報酬 {:+.1}%：偏強。追價需量能與估值配合，避免一次重押。", r));
        } else if r > 0.0 {
            sug.push(format!("區間報酬 {:+.1}%：溫和上漲，較適合分批而非追高。", r));
        } else if r > -10.0 {
            sug.push(format!("區間報酬 {:+.1}%：小幅回檔；基本面未惡化時可作觀察性布局參考。", r));
        } else {
            risks.push(format!("區間報酬 {:+.1}%：回撤較深，不宜機械攤平，先確認支撐與財報。", r));
        }
    }
    if let Some(rsi) = m.rsi14 {
        if rsi < 30.0 {
            sug.push(format!("RSI(14)≈{:.1}：近超賣，短線反彈機率上升，仍需量能確認。", rsi));
        } else if rsi > 70.0 {
            risks.push(format!("RSI(14)≈{:.1}：偏超買，短線追價風險高。", rsi));
        } else {
            sug.push(format!("RSI(14)≈{:.1}：中性區間，以均線與結構為主。", rsi));
        }
    }
    match (m.above_sma20, m.above_sma50, m.above_sma200) {
        (Some(true), Some(true), Some(true)) => {
            sug.push("站上 20／50／200 日均線，趨勢結構偏多。".into());
        }
        (Some(false), Some(false), Some(false)) => {
            risks.push("低於主要均線，中短期結構偏弱；偏「待市場重新認同」階段。".into());
        }
        _ => sug.push("均線多空交雜，屬整理／修復；宜等站回關鍵均線再提高部位。".into()),
    }
    if let Some(mdd) = m.max_drawdown_pct {
        if mdd < -20.0 {
            risks.push(format!("區間最大回撤 {:.1}%，波動大，加碼節奏宜保守。", mdd));
        }
    }
    if let Some(c) = m.last_close {
        if (268.0..=278.0).contains(&c) {
            sug.push("現價接近第一支撐觀察區 $270–275，觀察是否守穩與量能。".into());
        }
        if c < 263.0 {
            risks.push("低於第二支撐觀察區 $263 附近，建議暫停加碼、重檢邏輯。".into());
        }
        if (290.0..=300.0).contains(&c) {
            sug.push("接近壓力觀察區 $292–295；突破需放量，否則留意假突破。".into());
        }
    }

    // —— 專業面 ——
    pro.push(format!("趨勢偏向：{}", m.trend_bias));
    if let Some(v) = m.volatility_ann_pct {
        pro.push(format!(
            "年化已實現波動約 {:.1}%：{}",
            v,
            if v > 35.0 {
                "波動偏高，部位宜降或拉長加碼間隔"
            } else if v < 18.0 {
                "波動相對溫和"
            } else {
                "波動中等"
            }
        ));
    }
    if let Some(r) = m.volume_vs_avg {
        pro.push(format!(
            "末日成交量相對區間均量約 {:.0}%：{}",
            r * 100.0,
            if r < 0.7 {
                "量能偏弱，反彈確認力不足"
            } else if r > 1.3 {
                "量能放大，需分辨是突破量或出貨量"
            } else {
                "量能大致正常"
            }
        ));
    }
    if let Some(d) = m.dist_to_52w_high_pct {
        pro.push(format!("距 52 週高約 {:+.1}%（越負越深回檔）。", d));
    }
    if let Some(d) = m.dist_to_52w_low_pct {
        pro.push(format!("距 52 週低約 {:+.1}%。", d));
    }
    if let Some(pe) = q.pe {
        pro.push(format!(
            "本益比約 {:.1}：{}",
            pe,
            if pe > 35.0 {
                "估值偏貴，更需成長與 FCF 驗證"
            } else if pe < 18.0 {
                "相對便宜，需排除結構性利空"
            } else {
                "估值大致中性，視成長定價"
            }
        ));
    }
    if let Some(mc) = q.market_cap {
        pro.push(format!("市值約 {:.0} 億美元等級（{:.2}T）。", mc / 1e8, mc / 1e12));
    }
    pro.push("專業檢查清單：① Search 變現 vs 查詢量 ② Cloud 營收與營業利益率 ③ CapEx／FCF ④ 折舊增速 ⑤ 增量 ROIC vs WACC。".into());
    pro.push("價量配合：上漲放量、回檔縮量較健康；跌破支撐放量則優先防守。".into());

    // —— 卦象 ——
    hex.push("本卦風澤中孚（初九、九二、六四、九五動）→ 之卦火地晉。".into());
    hex.push("初九：穩根基，先確認搜尋／廣告獲利。".into());
    hex.push("九二：Cloud／AI 獲客戶呼應則中長期偏正面。".into());
    hex.push("六四：CapEx 須轉現金流；反彈但 FCF 未改善勿急追。".into());
    hex.push("九五：生態系互帶才是「有孚攣如」。".into());
    if m.above_sma50 == Some(false) {
        hex.push("技術面偏中孚「待認同」，尚未全面進入晉。".into());
    } else {
        hex.push("均線改善時較近晉卦「逐步顯現」。".into());
    }

    risks.push("公開 API 有延遲；正式決策請核對 Alphabet IR／SEC。".into());
    risks.push("不構成投資建議；AI CapEx、FCF、Search 變現須每季重估。".into());

    // —— 未來各季出手建議（依當前結構動態微調） ——
    let weak = m.above_sma50 == Some(false) || m.above_sma20 == Some(false);
    let oversold = m.rsi14.map(|r| r < 35.0).unwrap_or(false);
    let strong = m.above_sma20 == Some(true) && m.above_sma50 == Some(true);

    let q1 = QuarterlyAdvice {
        quarter: "2026 Q4（約 12 月～2027/02）".into(),
        stance: if weak {
            "觀察／試探布局".into()
        } else {
            "分批建立".into()
        },
        actions: if weak {
            vec![
                "以 $270–275 支撐是否守穩為第一決策點；未守穩不提高部位。".into(),
                if oversold {
                    "RSI 偏低，可規劃「觀察性」小比例資金（如新增資金 15–25%），嚴格停損邏輯。".into()
                } else {
                    "結構仍弱時優先保留現金，等站回 20 日均線再動第一批。".into()
                },
                "同步追蹤 Q4 指引中的 CapEx 與 Cloud 利潤率表述。".into(),
            ]
        } else {
            vec![
                "結構偏多時，回檔至 20 日均線附近可分批，而非追日間高點。".into(),
                "第一批建議不超過新增資金 25–30%。".into(),
            ]
        },
        watch: vec![
            "成交量：反彈是否放量".into(),
            "是否守住 $263–270 帶".into(),
            "法說會對 2027 CapEx 的措辭".into(),
        ],
    };

    let q2 = QuarterlyAdvice {
        quarter: "2027 Q1（約 3～5 月）".into(),
        stance: "趨勢確認期".into(),
        actions: vec![
            if strong {
                "若已站穩 50 日均線且突破 $295 附近，可考慮第二批（新增資金約 30–35%）。".into()
            } else {
                "等待站回 $280–285 且量能配合，再執行第二批；否則維持核心、不加碼。".into()
            },
            "核對 2026 全年／Q4 財報：FCF、折舊、Cloud 營業利益率。".into(),
            "六四階段：若股價漲但 FCF 惡化，暫緩追價。".into(),
        ],
        watch: vec![
            "$292–295 壓力能否有效突破".into(),
            "Search 廣告成長 vs 查詢量".into(),
            "Cloud 積壓訂單轉化".into(),
        ],
    };

    let q3 = QuarterlyAdvice {
        quarter: "2027 Q2（約 6～8 月）".into(),
        stance: "晉卦進展檢視".into(),
        actions: vec![
            "若已站上 50／200 日均線帶（約 $315–335 觀察），可評估第三批或將核心轉「持有+再平衡」。".into(),
            "檢視上半年增量 ROIC／FCF 是否跟上 CapEx；未跟上則降低新增比例。".into(),
            "避免在財報前一日一次性重倉。".into(),
        ],
        watch: vec![
            "200 日均線方向與斜率".into(),
            "AI Mode 變現相關管理層評論".into(),
            "同業雲端資本支出與需求數據".into(),
        ],
    };

    let q4 = QuarterlyAdvice {
        quarter: "2027 Q3～Q4（約 9～12 月）".into(),
        stance: "成果與再配置".into(),
        actions: vec![
            "以全年 FCF 與 ROIC 走勢決定：續抱核心、減碼或戰略性加碼。".into(),
            "若情境偏「AI 成功但股東回報差」，降低權重、提高現金或對沖。".into(),
            "定期定額者：此時檢視平均成本與目標權重，避免無限加碼。".into(),
        ],
        watch: vec![
            "全年 CapEx vs 營業現金流".into(),
            "Search 市占與廣告商預算流向".into(),
            "估值是否遠高於成長所能支撐".into(),
        ],
    };

    if sug.is_empty() {
        sug.push("已完成區間計算；請結合專業面與各季建議綜合判斷。".into());
    }

    (sug, risks, hex, pro, vec![q1, q2, q3, q4])
}


fn build_dca(m: &ComputedMetrics, q: &QuoteInfo, bars: &[PriceBar]) -> DcaAnalysis {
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
        let unit = 1000.0; // 每期假設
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
        let pnl_pct = if avg > 0.0 { (end / avg - 1.0) * 100.0 } else { 0.0 };
        (
            format!(
                "示意回測（非實盤）：若區間內對每一根K線投入固定金額，平均成本約 {:.2}，期末收盤 {:.2}，相對平均成本約 {:+.1}%（共約 {:.0} 期）。",
                avg, end, pnl_pct, n
            ),
            pnl_pct,
        )
    } else {
        ("樣本不足，略過等額買入示意回測。".into(), 0.0)
    };
    findings.push(sim_note);

    if let Some(r) = ret {
        findings.push(format!(
            "所選區間報酬約 {:+.1}%：定期定額在「先跌後漲」時較易降低平均成本；單邊急漲區間則後期買入成本偏高。",
            r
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
            "參考現價／最新收盤約 {:.2}；與框架支撐 $270–275、壓力 $292–295 對照，可決定定額是「全額執行」或「減額／暫停加碼」。",
            c
        ));
    }

    // 總評邏輯
    let mut score = 50i32;
    if let Some(d) = mdd {
        if d < -15.0 {
            score += 10; // 有回撤，定額較有意義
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
        score += 5; // 偏弱結構下定額優於一把梭
    }
    if m.above_sma20 == Some(true) && m.above_sma50 == Some(true) && m.above_sma200 == Some(true) {
        score -= 5; // 已多頭，定額仍可但勿加大單期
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
    score = score.clamp(15, 90);

    let (verdict, suitability, pace) = if score >= 65 {
        (
            "適合以定期定額為主軸（搭配條件式暫停）".into(),
            format!("綜合評分約 {}/100：所選區間的波動與回撤，使「分批買入」比單筆進場更合理。", score),
            "建議維持固定週期與固定金額；僅在基本面惡化或跌破預設防守價時暫停，而不是因短線上漲就停扣。".into(),
        )
    } else if score >= 45 {
        (
            "可執行定期定額，但應降低單期金額或拉長間隔".into(),
            format!("綜合評分約 {}/100：定額仍優於情緒化買賣，但目前位置或波動使「全額積極定額」的性價比一般。", score),
            "建議單期金額降為原計畫的 50–70%，或週期由每 10 天改為每 15–20 天，保留彈性資金。".into(),
        )
    } else {
        (
            "暫緩新增大額定期定額，先觀察結構".into(),
            format!("綜合評分約 {}/100：偏強超買、或風險訊號較多時，新開／加大定額容易買在相對高位。", score),
            "已有定額可考慮「維持但不加碼」；新建計畫建議等 RSI 回落或站穩關鍵均線後再啟動。".into(),
        )
    };

    recs.push((
        "採用固定金額、固定週期（例如每 10 日 $1,000）".into(),
        "原因：所選區間若存在明顯回撤與中等以上波動，固定金額能在低價自動買入較多股數，降低「只敢在漲時買」的行為偏差。".into(),
    ));
    recs.push((
        "設定暫停條件，而非無限加碼".into(),
        "原因：客觀數據若出現「跌破第二支撐觀察區、或 FCF／Search 變現持續惡化」屬基本面風險，定額無法對沖企業價值惡化；暫停是風控而非擇時炫技。".into(),
    ));
    if m.above_sma50 == Some(false) {
        recs.push((
            "結構偏弱階段：定額優於一次重押".into(),
            "原因：目前未站上 50 日均線（或等價結構偏弱），單筆大額買入的時機風險高；定額把風險分散到多個時點，與中孚「先守信、再進展」一致。".into(),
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
                format!("原因：RSI≈{:.0} 顯示短線買盤較熱，此時增加定額金額，邊際股數偏少，等待回檔再維持原金額較符合紀律。", rs),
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
        "與卦象節奏對齊：先累積、再確認、後檢視".into(),
        "原因：中孚重信任與驗證，晉重逐步進展；定額對應「持續累積」，各季財報與 FCF 對應「驗證」，兩者分開才不會把信仰當加碼理由。".into(),
    ));

    let example_note = match last {
        Some(px) if px > 0.0 => format!(
            "若每期固定 $1,000、參考價 {:.2}，約可買 {:.2} 股／期；價格越低同期股數越多。實際股數隨成交價與費用變化。",
            px,
            1000.0 / px
        ),
        _ => "請在有有效現價後再估算每期可買股數。".into(),
    };

    DcaAnalysis {
        suitability,
        pace,
        verdict,
        findings,
        recommendations: recs,
        example_note,
    }
}


fn run_fetch(ticker: &str, preset: PeriodPreset) -> AnalysisBundle {
    let mut bundle = AnalysisBundle {
        fetched_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
        source_urls: vec![
            (
                "Yahoo Finance".into(),
                format!("https://finance.yahoo.com/quote/{}", ticker),
            ),
            ("Alphabet IR".into(), "https://abc.xyz/investor/".into()),
            (
                "SEC EDGAR".into(),
                "https://www.sec.gov/edgar/searchedgar/companysearch.html".into(),
            ),
        ],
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
                bundle.quote.fifty_two_high = bars.iter().map(|b| b.high).fold(None, |a, b| {
                    Some(a.map_or(b, |x: f64| x.max(b)))
                });
            }
            if bundle.quote.fifty_two_low.is_none() {
                bundle.quote.fifty_two_low = bars.iter().map(|b| b.low).fold(None, |a, b| {
                    Some(a.map_or(b, |x: f64| x.min(b)))
                });
            }
            if bundle.quote.prev_close.is_none() && bars.len() >= 2 {
                bundle.quote.prev_close = Some(bars[bars.len() - 2].close);
            }
            bundle.bars = bars;
            bundle.metrics = compute_metrics(&bundle.bars, &bundle.quote);
            let (s, r, h, p, q) = build_analysis(&bundle.metrics, &bundle.quote);
            bundle.suggestions = s;
            bundle.risks = r;
            bundle.hexagram_notes = h;
            bundle.pro_notes = p;
            bundle.quarterly = q;
            bundle.dca = build_dca(&bundle.metrics, &bundle.quote, &bundle.bars);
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
// 圖表：X 軸用索引，label_formatter 顯示年月日；滑鼠指向顯示價量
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

    // 也畫一層透明點便於游標吸附
    let pts: PlotPoints = bars
        .iter()
        .enumerate()
        .map(|(i, b)| [i as f64, b.close])
        .collect();

    let dates_c = dates.clone();
    let bars_c = bars.to_vec();

    Plot::new("price_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
        .label_formatter(move |name, val| {
            let idx = val.x.round() as isize;
            if idx < 0 || idx as usize >= n {
                return String::new();
            }
            let i = idx as usize;
            let b = &bars_c[i];
            if name == "Close" || name.is_empty() || name == "點" {
                format!(
                    "{}\n收盤 {:.2}\n開 {:.2} 高 {:.2} 低 {:.2}\n量 {:.2}M",
                    dates_c[i],
                    b.close,
                    b.open,
                    b.high,
                    b.low,
                    b.volume / 1e6
                )
            } else {
                format!("{}\n{}: {:.2}", dates_c[i], name, val.y)
            }
        })
        .x_axis_formatter(move |mark, _range| {
            let i = mark.value.round() as isize;
            if i < 0 || i as usize >= dates.len() {
                String::new()
            } else {
                // 顯示 MM-DD 或 YYYY-MM 視密度
                let d = &dates[i as usize];
                if dates.len() > 120 {
                    d.get(0..7).unwrap_or(d).to_string() // YYYY-MM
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

fn plot_volume_with_dates(ui: &mut egui::Ui, bars: &[PriceBar], height: f32) {
    if bars.is_empty() {
        return;
    }
    let dates: Vec<String> = bars.iter().map(|b| b.date.clone()).collect();
    let n = bars.len();
    let vol_bars: Vec<Bar> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| Bar::new(i as f64, b.volume / 1e6).name(format!("{:.2}M", b.volume / 1e6)))
        .collect();
    let dates_c = dates.clone();
    let bars_c = bars.to_vec();

    Plot::new("vol_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
        .label_formatter(move |_name, val| {
            let idx = val.x.round() as isize;
            if idx < 0 || idx as usize >= n {
                return String::new();
            }
            let i = idx as usize;
            format!(
                "{}\n成交量 {:.2} 百萬股\n收盤 {:.2}",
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

    Plot::new("sma_plot")
        .height(height)
        .allow_zoom(true)
        .allow_drag(true)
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
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Fetch,
    Charts,
    Metrics,
    Pro,
    Advice,
    Dca,
    Quarterly,
    Hexagram,
    Sources,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Fetch => "時段與擷取",
            Tab::Charts => "趨勢圖表",
            Tab::Metrics => "計算指標",
            Tab::Pro => "專業面分析",
            Tab::Advice => "客觀建議",
            Tab::Dca => "定期定額分析",
            Tab::Quarterly => "各季出手建議",
            Tab::Hexagram => "卦象框架",
            Tab::Sources => "資料來源",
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
                    Tab::Metrics,
                    Tab::Pro,
                    Tab::Advice,
                    Tab::Dca,
                    Tab::Quarterly,
                    Tab::Hexagram,
                    Tab::Sources,
                ] {
                    if ui
                        .selectable_label(self.tab == t, RichText::new(t.label()).size(self.s(13.0)))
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
                .selectable_label(self.market == Market::US, RichText::new("  美股 US  ").size(self.s(14.0)))
                .clicked()
            {
                self.market = Market::US;
                self.hot_index = 0;
                self.apply_hot_selection();
                self.custom_ticker.clear();
            }
            if ui
                .selectable_label(self.market == Market::TW, RichText::new("  台股 TW  ").size(self.s(14.0)))
                .clicked()
            {
                self.market = Market::TW;
                self.hot_index = 0;
                self.apply_hot_selection();
                self.custom_ticker.clear();
            }
        });

        // 前十大熱門下拉
        let hot_title = format!("{}前十大熱門股（下拉選）", self.market.label());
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
            ui.label(RichText::new(if self.market == Market::TW {
                "台股代號（例 2330 或 2330.TW）"
            } else {
                "美股代號（例 AAPL）"
            }).size(self.s(12.5)));
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.custom_ticker)
                    .desired_width(140.0)
                    .hint_text(if self.market == Market::TW { "2330" } else { "AAPL" }),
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
            self.status = format!("擷取中 {}（{}／{}）…", ticker, self.market.label(), self.preset.label());
            let bundle = run_fetch(&ticker, self.preset);
            self.status = if let Some(ref e) = bundle.error {
                format!("完成（警告）：{}", e.chars().take(100).collect::<String>())
            } else {
                format!("完成｜{}｜{} 筆｜{}", ticker, bundle.bars.len(), bundle.fetched_at)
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
        self.body(ui, "X 軸為年月日；滑鼠移到資料點／柱上可顯示該日收盤、高低、成交量。");
        let Some(ref b) = self.bundle else {
            self.body(ui, "請先擷取數據。");
            return;
        };
        if b.bars.is_empty() {
            self.body(ui, "無 K 線。");
            return;
        }
        self.sub(ui, "收盤價");
        plot_price_with_dates(ui, &b.bars, 230.0);
        self.sub(ui, "成交量（百萬股）");
        plot_volume_with_dates(ui, &b.bars, 130.0);
        if b.bars.len() >= 20 {
            self.sub(ui, "收盤 vs SMA20");
            plot_sma_with_dates(ui, &b.bars, 190.0);
        }
        if let (Some(lo), Some(hi)) = (b.metrics.low, b.metrics.high) {
            self.body(ui, &format!("區間最低 {:.2} ／ 最高 {:.2}", lo, hi));
        }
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
                    q.prev_close.map(|x| format!("{:.2}", x)).unwrap_or("-".into()),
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
                    q.volume.map(|x| format!("{:.2}M", x / 1e6)).unwrap_or("-".into()),
                ),
                (
                    "平均量",
                    q.avg_volume.map(|x| format!("{:.2}M", x / 1e6)).unwrap_or("-".into()),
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
                        m.sma200
                            .map(|x| format!("{:.2}", x))
                            .unwrap_or("-".into())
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
        self.body(ui, "• 趨勢跟隨：空頭排列下只做觀察單，多頭排列才提高倉位上限。");
        self.body(ui, "• 價量：突破關鍵壓力需放量；跌破支撐放量則減碼優先於攤平。");
        self.body(ui, "• 財報窗口：重大財報前控制敞口；財報後依 FCF／Cloud 利潤再決策。");
        self.body(ui, "• 風險預算：單一個股新增資金分批，預留 20% 以上彈性資金。");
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
        if self.ticker.to_uppercase().starts_with("GOOG") {
            self.body(ui, "GOOG 參考：支撐 $270–275、$263–264｜壓力 $292–295、$315–320");
        } else if let Some(ref b) = self.bundle {
            if let (Some(lo), Some(hi), Some(last)) = (b.metrics.low, b.metrics.high, b.metrics.last_close) {
                self.body(ui, &format!(
                    "本區間低 {:.2}／高 {:.2}／最新 {:.2}；建議以 SMA20／50 與區間高低作為觀察，非預測目標價。",
                    lo, hi, last
                ));
            }
        }
    }


    fn ui_dca(&self, ui: &mut egui::Ui) {
        self.h(ui, "定期定額（DCA）分析與建議");
        self.body(
            ui,
            "以下完全依「你所選時間區間」擷取到的價量與計算指標推導，並說明結論與原因。非投資保證。",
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

        self.sub(ui, "分析結果（數據依據）");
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
            "若與先前「每 10 天 $1,000、約 19 期」計畫並用：以本頁總評決定是全額、減額或暫緩啟動，各季出手建議頁決定是否在特定季提高／暫停。",
        );
    }

    fn ui_quarterly(&self, ui: &mut egui::Ui) {
        self.h(ui, "未來各季段出手建議");
        self.body(
            ui,
            "依目前擷取結果之趨勢／RSI／均線動態生成，並對齊中孚→晉節奏。非保證報酬，須每季重估。",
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
        self.body(ui, "Q4 觀察／試探 15–25% → Q1 趨勢確認 30–35% → Q2 進展 20–30% → 保留 20%+ 彈性。");
        self.body(ui, "若關鍵支撐失守或 FCF／Search 變現惡化：暫停後續批次，不機械加碼。");
    }

    fn ui_hex(&self, ui: &mut egui::Ui) {
        self.h(ui, "卦象框架：中孚 → 晉");
        let is_goog = self.ticker.to_uppercase().starts_with("GOOG");
        if !is_goog {
            self.body(
                ui,
                "完整「風澤中孚變火地晉」敘事原為 GOOG 專屬占卜框架。其他美股／台股仍顯示通用「先驗證再進展」原則，並依本次數據均線狀態給出簡要對應。",
            );
        }
        if let Some(ref b) = self.bundle {
            for h in &b.hexagram_notes {
                self.body(ui, &format!("• {}", h));
            }
        } else {
            self.body(ui, "擷取後將依均線狀態微調表述。");
        }
        self.sub(ui, "原則");
        self.body(ui, "有信而後進，有據而後守，有盛而知止。");
    }

    fn ui_sources(&self, ui: &mut egui::Ui) {
        self.h(ui, "資料來源");
        self.body(ui, "Yahoo Finance chart／quoteSummary｜Alphabet IR｜SEC EDGAR");
        if let Some(ref b) = self.bundle {
            for (n, u) in &b.source_urls {
                self.body(ui, &format!("{} — {}", n, u));
            }
        }
        ui.colored_label(
            Color32::GRAY,
            RichText::new("僅供研究教育，不構成投資建議。").size(self.s(12.5)),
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
        "goog_zhongfu_jin_analysis",
        options,
        Box::new(|cc| {
            load_chinese_font(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(App::default()))
        }),
    )
}
