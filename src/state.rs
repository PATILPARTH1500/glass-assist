use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetKind {
    Checklist,
    Spotify,
    Iphone,
    Focus,
    Controls,
    System,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 6] = [
        WidgetKind::Checklist,
        WidgetKind::Spotify,
        WidgetKind::Iphone,
        WidgetKind::Focus,
        WidgetKind::Controls,
        WidgetKind::System,
    ];

    pub fn key(self) -> &'static str {
        match self {
            WidgetKind::Checklist => "checklist",
            WidgetKind::Spotify => "spotify",
            WidgetKind::Iphone => "iphone",
            WidgetKind::Focus => "focus",
            WidgetKind::Controls => "controls",
            WidgetKind::System => "system",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            WidgetKind::Checklist => "Checklist",
            WidgetKind::Spotify => "Spotify",
            WidgetKind::Iphone => "iPhone 11",
            WidgetKind::Focus => "Focus",
            WidgetKind::Controls => "Controls",
            WidgetKind::System => "System",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            WidgetKind::Checklist => "Todo",
            WidgetKind::Spotify => "Spotify",
            WidgetKind::Iphone => "iPhone",
            WidgetKind::Focus => "Focus",
            WidgetKind::Controls => "Controls",
            WidgetKind::System => "System",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PinMode {
    Desktop,
    Top,
}

impl Default for PinMode {
    fn default() -> Self {
        PinMode::Top
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GlassStyle {
    #[default]
    Frosted,
    MuelleGlass,
}

impl GlassStyle {
    pub fn toggle(self) -> Self {
        match self {
            GlassStyle::Frosted => GlassStyle::MuelleGlass,
            GlassStyle::MuelleGlass => GlassStyle::Frosted,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GlassStyle::Frosted => "Frosted White",
            GlassStyle::MuelleGlass => "Muelle Glass",
        }
    }
}

fn de_u32_lenient<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .map(|x| x.min(u32::MAX as u64) as u32)
            .or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u32))
            .unwrap_or(0),
        _ => 0,
    })
}

fn de_f32_lenient<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(serde_json::Value::Number(n)) => n.as_f64().map(|f| f as f32).unwrap_or(0.0),
        _ => 0.0,
    })
}

fn de_bool_lenient<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(serde_json::Value::Bool(b)) => b,
        _ => false,
    })
}

fn de_opt_i32_lenient<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(serde_json::Value::Number(n)) => n
            .as_i64()
            .map(|x| x as i32)
            .or_else(|| n.as_f64().map(|f| f.round() as i32)),
        _ => None,
    })
}

fn de_weeks_lenient<'de, D>(deserializer: D) -> Result<BTreeMap<String, u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<BTreeMap<String, serde_json::Value>>::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    if let Some(map) = raw {
        for (k, v) in map {
            let val = match v {
                serde_json::Value::Number(n) => n
                    .as_u64()
                    .map(|x| x as u32)
                    .or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u32))
                    .unwrap_or(0),
                _ => 0,
            };
            out.insert(k, val);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaskConfig {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub step_label: Option<String>,
    #[serde(default = "default_done_text")]
    pub done_text: String,
}

fn default_done_text() -> String {
    "Done".into()
}

pub fn default_tasks() -> Vec<TaskConfig> {
    vec![
        TaskConfig {
            id: "protein".into(),
            label: "100g Protein".into(),
            step_label: Some("+25g".into()),
            done_text: "Done".into(),
        },
        TaskConfig {
            id: "steps".into(),
            label: "10k Steps".into(),
            step_label: Some("+2k".into()),
            done_text: "Done".into(),
        },
        TaskConfig {
            id: "study".into(),
            label: "Study Session".into(),
            step_label: Some("+1h".into()),
            done_text: "Done".into(),
        },
        TaskConfig {
            id: "gym".into(),
            label: "Gym".into(),
            step_label: None,
            done_text: "Done".into(),
        },
        TaskConfig {
            id: "noporn".into(),
            label: "No Porn".into(),
            step_label: None,
            done_text: "Clean".into(),
        },
        TaskConfig {
            id: "sleep".into(),
            label: "8 hrs Sleep".into(),
            step_label: None,
            done_text: "Rested".into(),
        },
    ]
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DayProgress {
    #[serde(default, deserialize_with = "de_u32_lenient")]
    pub protein: u32,
    #[serde(default, deserialize_with = "de_u32_lenient")]
    pub steps: u32,
    #[serde(default, deserialize_with = "de_f32_lenient")]
    pub study: f32,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub gym: bool,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub noporn: bool,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub sleep: bool,
    #[serde(default)]
    pub custom: BTreeMap<String, bool>,
}

impl DayProgress {
    pub fn completed_count(&self) -> usize {
        let mut n = 0;
        if self.protein >= 100 {
            n += 1;
        }
        if self.steps >= 10 {
            n += 1;
        }
        if self.study >= 5.99 {
            n += 1;
        }
        if self.gym {
            n += 1;
        }
        if self.noporn {
            n += 1;
        }
        if self.sleep {
            n += 1;
        }
        n
    }

    pub fn is_all_done(&self) -> bool {
        self.completed_count() == 6
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowPos {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default = "default_tasks")]
    pub tasks: Vec<TaskConfig>,
    #[serde(default)]
    pub days: BTreeMap<String, DayProgress>,
    #[serde(default, deserialize_with = "de_weeks_lenient")]
    pub weeks: BTreeMap<String, u32>,
    #[serde(default)]
    pub ball_pos: Option<WindowPos>,
    #[serde(default)]
    pub popout_positions: BTreeMap<String, WindowPos>,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub locked: bool,
    #[serde(default)]
    pub pin_mode: PinMode,
    #[serde(default)]
    pub glass_style: GlassStyle,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tasks: default_tasks(),
            days: BTreeMap::new(),
            weeks: BTreeMap::new(),
            ball_pos: None,
            popout_positions: BTreeMap::new(),
            locked: false,
            pin_mode: PinMode::Top,
            glass_style: GlassStyle::Frosted,
        }
    }
}

#[derive(Debug, Deserialize)]
struct LegacyState {
    #[serde(default)]
    days: BTreeMap<String, DayProgress>,
    #[serde(default, deserialize_with = "de_weeks_lenient")]
    weeks: BTreeMap<String, u32>,
    #[serde(default, rename = "orbX", deserialize_with = "de_opt_i32_lenient")]
    orb_x: Option<i32>,
    #[serde(default, rename = "orbY", deserialize_with = "de_opt_i32_lenient")]
    orb_y: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_i32_lenient")]
    x: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_i32_lenient")]
    y: Option<i32>,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    locked: bool,
    #[serde(default, rename = "pinMode")]
    pin_mode: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FocusTimerState {
    pub preset_mins: u32,
    pub remaining_secs: u32,
    pub running: bool,
    end_instant: Option<Instant>,
}

impl Default for FocusTimerState {
    fn default() -> Self {
        Self {
            preset_mins: 25,
            remaining_secs: 25 * 60,
            running: false,
            end_instant: None,
        }
    }
}

impl FocusTimerState {
    pub fn set_preset(&mut self, mins: u32) {
        self.preset_mins = mins.max(1);
        self.remaining_secs = self.preset_mins * 60;
        self.running = false;
        self.end_instant = None;
    }

    pub fn start_at(&mut self, now: Instant) {
        if self.remaining_secs == 0 {
            self.remaining_secs = self.preset_mins * 60;
        }
        self.running = true;
        self.end_instant = Some(now + Duration::from_secs(self.remaining_secs as u64));
    }

    pub fn toggle_run(&mut self) {
        if self.running {
            let now = Instant::now();
            let _ = self.sync_at(now);
            self.running = false;
            self.end_instant = None;
        } else {
            self.start_at(Instant::now());
        }
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.end_instant = None;
        self.remaining_secs = self.preset_mins * 60;
    }

    /// Sync remaining seconds against monotonic wall clock (zero drift).
    /// Returns `Some(preset_mins)` when countdown reaches 00:00.
    pub fn sync_at(&mut self, now: Instant) -> Option<u32> {
        if !self.running {
            return None;
        }
        let end = self.end_instant.unwrap_or(now);
        if now >= end {
            self.remaining_secs = 0;
            self.running = false;
            self.end_instant = None;
            Some(self.preset_mins)
        } else {
            let rem = end.saturating_duration_since(now);
            // Round up fractional seconds slightly so 25:00 -> 24:59 happens cleanly at 1.0s
            self.remaining_secs = rem.as_secs() as u32 + if rem.subsec_millis() > 500 { 1 } else { 0 };
            if self.remaining_secs > self.preset_mins * 60 {
                self.remaining_secs = self.preset_mins * 60;
            }
            None
        }
    }

    /// Advance timer by 1 second (kept for deterministic unit tests).
    pub fn tick_one_sec(&mut self) -> Option<u32> {
        if !self.running {
            return None;
        }
        if self.remaining_secs > 1 {
            self.remaining_secs -= 1;
            None
        } else {
            self.remaining_secs = 0;
            self.running = false;
            self.end_instant = None;
            Some(self.preset_mins)
        }
    }

    pub fn progress_fraction(&self) -> f32 {
        let total = (self.preset_mins * 60).max(1) as f32;
        (1.0 - (self.remaining_secs as f32 / total)).clamp(0.0, 1.0)
    }
}

pub fn default_config_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("APPDATA")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".into());
        PathBuf::from(base).join("glass-assist").join("state.json")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home).join(".config/glass-assist/state.json")
    }
}

pub fn default_legacy_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("APPDATA")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".into());
        PathBuf::from(base)
            .join("daily-glass-widget")
            .join("state.json")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home).join(".config/daily-glass-widget/state.json")
    }
}

pub fn today_key() -> String {
    Local::now().date_naive().format("%Y-%m-%d").to_string()
}

pub fn week_key_for(date: NaiveDate) -> String {
    let iso = date.iso_week();
    format!("{}-W{:02}", iso.year(), iso.week())
}

pub fn current_week_key() -> String {
    week_key_for(Local::now().date_naive())
}

impl AppState {
    pub fn load_or_migrate(config_path: &Path, legacy_path: &Path) -> Self {
        if config_path.exists() {
            match fs::read_to_string(config_path) {
                Ok(raw) => match serde_json::from_str::<AppState>(&raw) {
                    Ok(st) => return st,
                    Err(e) => {
                        eprintln!(
                            "[glass-assist] Corrupt state file {:?}: {e}; preserving backup.",
                            config_path
                        );
                        let backup = config_path.with_extension("json.corrupt");
                        if !backup.exists() {
                            let _ = fs::rename(config_path, &backup);
                        }
                    }
                },
                Err(e) => {
                    eprintln!("[glass-assist] Failed to read {:?}: {e}", config_path);
                }
            }
            return AppState::default();
        }

        if legacy_path.exists() {
            match fs::read_to_string(legacy_path) {
                Ok(raw) => match serde_json::from_str::<LegacyState>(&raw) {
                    Ok(leg) => {
                        let ball_pos = match (leg.orb_x, leg.orb_y) {
                            (Some(x), Some(y)) => Some(WindowPos { x, y }),
                            _ => match (leg.x, leg.y) {
                                (Some(x), Some(y)) => Some(WindowPos { x, y }),
                                _ => None,
                            },
                        };
                        let pin_mode = match leg.pin_mode.as_deref() {
                            Some("desktop") => PinMode::Desktop,
                            _ => PinMode::Top,
                        };
                        let migrated = AppState {
                            tasks: default_tasks(),
                            days: leg.days,
                            weeks: leg.weeks,
                            ball_pos,
                            popout_positions: BTreeMap::new(),
                            locked: leg.locked,
                            pin_mode,
                            glass_style: GlassStyle::Frosted,
                        };
                        let _ = migrated.save_atomic(config_path);
                        return migrated;
                    }
                    Err(e) => {
                        eprintln!(
                            "[glass-assist] Failed to migrate legacy state {:?}: {e}",
                            legacy_path
                        );
                    }
                },
                Err(e) => {
                    eprintln!("[glass-assist] Failed to read legacy state {:?}: {e}", legacy_path);
                }
            }
        }

        AppState::default()
    }

    pub fn save_atomic(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        let data = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into());
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(data.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn today_mut(&mut self) -> &mut DayProgress {
        self.days.entry(today_key()).or_default()
    }

    pub fn today(&self) -> DayProgress {
        self.days.get(&today_key()).cloned().unwrap_or_default()
    }

    pub fn toggle_task(&mut self, id: &str) {
        let d = self.today_mut();
        match id {
            "protein" => d.protein = if d.protein >= 100 { 0 } else { 100 },
            "steps" => d.steps = if d.steps >= 10 { 0 } else { 10 },
            "study" => d.study = if d.study >= 5.99 { 0.0 } else { 6.0 },
            "gym" => d.gym = !d.gym,
            "noporn" => d.noporn = !d.noporn,
            "sleep" => d.sleep = !d.sleep,
            other => {
                let entry = d.custom.entry(other.to_string()).or_insert(false);
                *entry = !*entry;
            }
        }
    }

    pub fn add_task(&mut self, label: &str) -> Option<String> {
        let trimmed = label.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut idx = self.tasks.len() + 1;
        let id = loop {
            let cand = format!("custom_{idx}");
            if !self.tasks.iter().any(|t| t.id == cand) {
                break cand;
            }
            idx += 1;
        };
        self.tasks.push(TaskConfig {
            id: id.clone(),
            label: trimmed.chars().take(36).collect(),
            step_label: None,
            done_text: "Done".into(),
        });
        Some(id)
    }

    pub fn rename_task(&mut self, id: &str, new_label: &str) -> bool {
        let trimmed = new_label.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.label = trimmed.chars().take(36).collect();
            return true;
        }
        false
    }

    pub fn delete_task(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        self.tasks.len() < before
    }

    pub fn reset_default_tasks(&mut self) {
        self.tasks = default_tasks();
    }

    pub fn task_progress(&self, day: &DayProgress, task: &TaskConfig) -> (bool, f32, String) {
        match task.id.as_str() {
            "protein" => (
                day.protein >= 100,
                (day.protein as f32 / 100.0).min(1.0),
                format!("{}/100g", day.protein),
            ),
            "steps" => (
                day.steps >= 10,
                (day.steps as f32 / 10.0).min(1.0),
                format!("{}/10k", day.steps),
            ),
            "study" => {
                let s = if (day.study - day.study.round()).abs() < 0.05 {
                    format!("{}/6h", day.study.round() as u32)
                } else {
                    format!("{:.1}/6h", day.study)
                };
                (day.study >= 5.99, (day.study / 6.0).min(1.0), s)
            }
            "gym" => (day.gym, if day.gym { 1.0 } else { 0.0 }, String::new()),
            "noporn" => (day.noporn, if day.noporn { 1.0 } else { 0.0 }, String::new()),
            "sleep" => (day.sleep, if day.sleep { 1.0 } else { 0.0 }, String::new()),
            other => {
                let done = day.custom.get(other).copied().unwrap_or(false);
                (done, if done { 1.0 } else { 0.0 }, String::new())
            }
        }
    }

    pub fn day_completed_count(&self, day: &DayProgress) -> usize {
        self.tasks
            .iter()
            .filter(|t| self.task_progress(day, t).0)
            .count()
    }

    pub fn daily_total(&self) -> usize {
        self.tasks.len()
    }

    pub fn is_day_complete(&self, day: &DayProgress) -> bool {
        !self.tasks.is_empty() && self.day_completed_count(day) == self.tasks.len()
    }

    pub fn step_task(&mut self, id: &str, delta: i32) {
        let d = self.today_mut();
        match id {
            "protein" => {
                if delta > 0 && d.protein >= 100 {
                    d.protein = 0;
                } else {
                    d.protein = (d.protein as i32 + delta).clamp(0, 100) as u32;
                }
            }
            "steps" => {
                if delta > 0 && d.steps >= 10 {
                    d.steps = 0;
                } else {
                    d.steps = (d.steps as i32 + delta).clamp(0, 10) as u32;
                }
            }
            "study" => {
                if delta > 0 && d.study >= 5.99 {
                    d.study = 0.0;
                } else {
                    d.study = (d.study + delta as f32).clamp(0.0, 6.0);
                }
            }
            _ => {}
        }
    }

    pub fn credit_study_minutes(&mut self, mins: u32) {
        let d = self.today_mut();
        let added = mins as f32 / 60.0;
        d.study = ((d.study + added) * 100.0).round() / 100.0;
        if d.study > 6.0 {
            d.study = 6.0;
        }
    }

    pub fn weekly_km(&self) -> u32 {
        *self.weeks.get(&current_week_key()).unwrap_or(&0)
    }

    pub fn step_weekly_km(&mut self, delta: i32) {
        let wk = current_week_key();
        let entry = self.weeks.entry(wk).or_insert(0);
        if delta > 0 && *entry >= 10 {
            *entry = 0;
        } else {
            *entry = (*entry as i32 + delta).clamp(0, 10) as u32;
        }
    }

    pub fn toggle_weekly_km(&mut self) {
        let wk = current_week_key();
        let entry = self.weeks.entry(wk).or_insert(0);
        *entry = if *entry >= 10 { 0 } else { 10 };
    }

    pub fn reset_today(&mut self) {
        self.days.insert(today_key(), DayProgress::default());
    }

    pub fn daily_completed_count(&self) -> usize {
        let d = self.today();
        self.day_completed_count(&d)
    }

    pub fn compute_streak_from(&self, today: NaiveDate) -> u32 {
        let mut streak = 0u32;
        let today_str = today.format("%Y-%m-%d").to_string();
        if self
            .days
            .get(&today_str)
            .is_some_and(|d| self.is_day_complete(d))
        {
            streak += 1;
        }
        let mut cursor = today;
        while let Some(prev) = cursor.pred_opt() {
            cursor = prev;
            let k = cursor.format("%Y-%m-%d").to_string();
            if self.days.get(&k).is_some_and(|d| self.is_day_complete(d)) {
                streak += 1;
            } else {
                break;
            }
        }
        streak
    }

    pub fn compute_streak(&self) -> u32 {
        self.compute_streak_from(Local::now().date_naive())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("glass-assist-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_legacy_migration_preserves_days_weeks_and_positions() {
        let dir = tmp_dir("migrate");
        let legacy = dir.join("legacy.json");
        let current = dir.join("state.json");
        fs::write(
            &legacy,
            r#"{
              "days": {
                "2026-12-29": {"protein": 100, "steps": 10, "study": 6, "gym": true, "noporn": true, "sleep": true},
                "2026-12-30": {"protein": 75, "steps": 4, "study": 2.5, "gym": false}
              },
              "weeks": {"2026-W53": 6},
              "orbX": 3716,
              "orbY": 38,
              "locked": true,
              "pinMode": "desktop"
            }"#,
        )
        .unwrap();

        let st = AppState::load_or_migrate(&current, &legacy);
        assert_eq!(st.days["2026-12-29"].protein, 100);
        assert!(st.days["2026-12-29"].is_all_done());
        assert!((st.days["2026-12-30"].study - 2.5).abs() < 0.01);
        assert_eq!(st.weeks["2026-W53"], 6);
        assert_eq!(st.ball_pos, Some(WindowPos { x: 3716, y: 38 }));
        assert!(st.locked);
        assert_eq!(st.pin_mode, PinMode::Desktop);
        assert!(current.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_custom_tasks_add_rename_toggle_delete_and_persist() {
        let dir = tmp_dir("custom-tasks");
        let cfg = dir.join("state.json");
        let mut st = AppState::default();
        assert_eq!(st.daily_total(), 6);

        let cid = st.add_task("Read 20 pages").expect("add custom task");
        assert_eq!(st.daily_total(), 7);
        assert!(st.rename_task(&cid, "Read 30 pages"));
        assert_eq!(st.tasks.last().unwrap().label, "Read 30 pages");

        st.toggle_task(&cid);
        assert_eq!(st.daily_completed_count(), 1);
        st.save_atomic(&cfg).unwrap();

        let reloaded = AppState::load_or_migrate(&cfg, &dir.join("none.json"));
        assert_eq!(reloaded.daily_total(), 7);
        assert_eq!(reloaded.daily_completed_count(), 1);
        assert_eq!(reloaded.tasks.last().unwrap().label, "Read 30 pages");

        let mut st2 = reloaded;
        assert!(st2.delete_task(&cid));
        assert_eq!(st2.daily_total(), 6);
        assert_eq!(st2.daily_completed_count(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_corrupt_state_falls_back_cleanly() {
        let dir = tmp_dir("corrupt");
        let current = dir.join("state.json");
        let legacy = dir.join("none.json");
        fs::write(&current, "{broken json!!!").unwrap();

        let st = AppState::load_or_migrate(&current, &legacy);
        assert!(st.days.is_empty());
        assert_eq!(st.pin_mode, PinMode::Top);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_corrupt_state_preserves_backup_file() {
        let dir = tmp_dir("corrupt_backup");
        let current = dir.join("state.json");
        let legacy = dir.join("none.json");
        fs::write(&current, "{broken json!!!").unwrap();

        let _st = AppState::load_or_migrate(&current, &legacy);
        let backup = dir.join("state.json.corrupt");
        assert!(backup.exists(), "expected corrupt backup at {:?}", backup);
        assert_eq!(fs::read_to_string(&backup).unwrap(), "{broken json!!!");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_legacy_migration_accepts_float_ints_and_nulls() {
        let dir = tmp_dir("legacy_floats");
        let legacy = dir.join("legacy.json");
        let current = dir.join("state.json");
        fs::write(
            &legacy,
            r#"{
              "days": {
                "2026-12-30": {"protein": 75.0, "steps": 10.0, "study": 3.5, "gym": null, "noporn": true}
              },
              "weeks": {"2026-W53": 6.0},
              "orbX": 3716.0,
              "orbY": null
            }"#,
        )
        .unwrap();

        let st = AppState::load_or_migrate(&current, &legacy);
        assert_eq!(st.days["2026-12-30"].protein, 75);
        assert_eq!(st.days["2026-12-30"].steps, 10);
        assert!(!st.days["2026-12-30"].gym);
        assert!(st.days["2026-12-30"].noporn);
        assert_eq!(st.weeks["2026-W53"], 6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_daily_tasks_steppers_toggle_and_streak() {
        let mut st = AppState::default();
        st.step_task("protein", 25);
        st.step_task("protein", 25);
        assert_eq!(st.today().protein, 50);
        st.step_task("protein", -25);
        assert_eq!(st.today().protein, 25);
        st.toggle_task("protein");
        assert_eq!(st.today().protein, 100);

        st.toggle_task("steps");
        st.toggle_task("study");
        st.toggle_task("gym");
        st.toggle_task("noporn");
        st.toggle_task("sleep");
        assert_eq!(st.daily_completed_count(), 6);

        let today = Local::now().date_naive();
        let yest = today.pred_opt().unwrap().format("%Y-%m-%d").to_string();
        st.days.insert(
            yest,
            DayProgress {
                protein: 100,
                steps: 10,
                study: 6.0,
                gym: true,
                noporn: true,
                sleep: true,
                custom: BTreeMap::new(),
            },
        );
        assert_eq!(st.compute_streak_from(today), 2);
    }

    #[test]
    fn test_focus_timer_credits_study_hours() {
        let mut st = AppState::default();
        let mut timer = FocusTimerState::default();
        timer.set_preset(25);
        timer.toggle_run();
        timer.remaining_secs = 1;
        let finished = timer.tick_one_sec();
        assert_eq!(finished, Some(25));
        assert!(!timer.running);
        st.credit_study_minutes(25);
        assert!((st.today().study - (25.0 / 60.0)).abs() < 0.01);

        st.credit_study_minutes(60 * 10);
        assert!((st.today().study - 6.0).abs() < 0.01);
        assert_eq!(st.today().completed_count(), 1);
    }

    #[test]
    fn test_focus_timer_sync_from_instant_has_zero_drift() {
        let mut timer = FocusTimerState::default();
        timer.set_preset(25);
        let t0 = Instant::now();
        timer.start_at(t0);
        assert_eq!(timer.sync_at(t0 + Duration::from_millis(1250)), None);
        assert_eq!(timer.remaining_secs, 25 * 60 - 1);
        assert_eq!(timer.sync_at(t0 + Duration::from_secs(25 * 60)), Some(25));
        assert_eq!(timer.remaining_secs, 0);
        assert!(!timer.running);
    }

    #[test]
    fn test_reset_today_keeps_history_and_weekly_run() {
        let mut st = AppState::default();
        st.days.insert(
            "2026-12-01".to_string(),
            DayProgress {
                gym: true,
                ..Default::default()
            },
        );
        st.toggle_task("gym");
        st.step_weekly_km(4);
        assert_eq!(st.weekly_km(), 4);

        st.reset_today();
        assert!(!st.today().gym);
        assert_eq!(st.weekly_km(), 4);
        assert!(st.days["2026-12-01"].gym);
    }

    #[test]
    fn test_glass_style_defaults_to_frosted_and_persists_muelle_glass() {
        let dir = tmp_dir("glass-style");
        let cfg = dir.join("state.json");
        let legacy = dir.join("legacy.json");

        // Legacy / older state.json without `glass_style` defaults cleanly to Frosted
        fs::write(&cfg, r#"{"locked":false,"pin_mode":"top"}"#).unwrap();
        let mut st = AppState::load_or_migrate(&cfg, &legacy);
        assert_eq!(st.glass_style, GlassStyle::Frosted);

        st.glass_style = st.glass_style.toggle();
        assert_eq!(st.glass_style, GlassStyle::MuelleGlass);
        st.save_atomic(&cfg).unwrap();

        let reloaded = AppState::load_or_migrate(&cfg, &legacy);
        assert_eq!(reloaded.glass_style, GlassStyle::MuelleGlass);
        assert_eq!(reloaded.glass_style.toggle(), GlassStyle::Frosted);
        let _ = fs::remove_dir_all(&dir);
    }
}
