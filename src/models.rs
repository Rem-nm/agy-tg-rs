#[derive(Debug, Clone, Copy)]
pub struct ModelVariant {
    pub id: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub effort: Option<&'static str>,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelFamily {
    pub key: &'static str,
    pub label: &'static str,
    #[allow(dead_code)]
    pub prompt_kind: &'static str,
    pub max_context_window: u64,
    pub variants: &'static [ModelVariant],
}

pub const MODEL_FAMILIES: &[ModelFamily] = &[
    ModelFamily {
        key: "neon",
        label: "⚡ Gemini 4 Neon",
        prompt_kind: "推理深度",
        max_context_window: 1_000_000,
        variants: &[
            ModelVariant { id: "gemini-4-neon-low", label: "Gemini 4 Neon (Low)", short_label: "Low（快速）", effort: Some("low") },
            ModelVariant { id: "gemini-4-neon-medium", label: "Gemini 4 Neon (Medium)", short_label: "Medium（均衡）", effort: Some("medium") },
            ModelVariant { id: "gemini-4-neon-high", label: "Gemini 4 Neon (High)", short_label: "High（深度）", effort: Some("high") },
            ModelVariant { id: "gemini-4-neon-xhigh", label: "Gemini 4 Neon (XHigh)", short_label: "XHigh（极深）", effort: Some("xhigh") },
        ],
    },
    ModelFamily {
        key: "carbon",
        label: "💎 Gemini 4 Carbon",
        prompt_kind: "推理深度",
        max_context_window: 1_000_000,
        variants: &[
            ModelVariant { id: "gemini-4-carbon-low", label: "Gemini 4 Carbon (Low)", short_label: "Low（快速）", effort: Some("low") },
            ModelVariant { id: "gemini-4-carbon-medium", label: "Gemini 4 Carbon (Medium)", short_label: "Medium（均衡）", effort: Some("medium") },
            ModelVariant { id: "gemini-4-carbon-high", label: "Gemini 4 Carbon (High)", short_label: "High（深度）", effort: Some("high") },
        ],
    },
    ModelFamily {
        key: "hydrogen",
        label: "🌀 Gemini 4 Hydrogen",
        prompt_kind: "推理深度",
        max_context_window: 1_000_000,
        variants: &[
            ModelVariant { id: "gemini-4-hydrogen-low", label: "Gemini 4 Hydrogen (Low)", short_label: "Low（快速）", effort: Some("low") },
            ModelVariant { id: "gemini-4-hydrogen-medium", label: "Gemini 4 Hydrogen (Medium)", short_label: "Medium（均衡）", effort: Some("medium") },
            ModelVariant { id: "gemini-4-hydrogen-high", label: "Gemini 4 Hydrogen (High)", short_label: "High（深度）", effort: Some("high") },
            ModelVariant { id: "gemini-4-hydrogen-xhigh", label: "Gemini 4 Hydrogen (XHigh)", short_label: "XHigh（极深）", effort: Some("xhigh") },
        ],
    },
    ModelFamily {
        key: "orchestrator",
        label: "🎯 Orchestrator",
        prompt_kind: "调度版本",
        max_context_window: 1_000_000,
        variants: &[
            ModelVariant { id: "gemini-pro-orchestrator-neon", label: "Orchestrator (Neon)", short_label: "Neon", effort: None },
            ModelVariant { id: "gemini-pro-orchestrator", label: "Orchestrator (Carbon)", short_label: "Carbon", effort: None },
            ModelVariant { id: "gemini-pro-orchestrator-argon", label: "Orchestrator (Argon)", short_label: "Argon", effort: None },
        ],
    },
    ModelFamily {
        key: "opus",
        label: "🧠 Claude Opus 5.5",
        prompt_kind: "推理深度",
        max_context_window: 200_000,
        variants: &[
            ModelVariant { id: "claude-opus-5-5-low", label: "Claude Opus 5.5 (Low)", short_label: "Low（快速）", effort: Some("low") },
            ModelVariant { id: "claude-opus-5-5-medium", label: "Claude Opus 5.5 (Medium)", short_label: "Medium（均衡）", effort: Some("medium") },
            ModelVariant { id: "claude-opus-5-5-high", label: "Claude Opus 5.5 (High)", short_label: "High（深度）", effort: Some("high") },
        ],
    },
    ModelFamily {
        key: "sonnet",
        label: "✨ Claude Sonnet 5.5",
        prompt_kind: "推理深度",
        max_context_window: 200_000,
        variants: &[
            ModelVariant { id: "claude-sonnet-5-5-low", label: "Claude Sonnet 5.5 (Low)", short_label: "Low（快速）", effort: Some("low") },
            ModelVariant { id: "claude-sonnet-5-5-medium", label: "Claude Sonnet 5.5 (Medium)", short_label: "Medium（均衡）", effort: Some("medium") },
            ModelVariant { id: "claude-sonnet-5-5-high", label: "Claude Sonnet 5.5 (High)", short_label: "High（深度）", effort: Some("high") },
        ],
    },
];

pub const EFFORT_LEVELS: &[&str] = &["low", "medium", "high", "xhigh"];
pub const EXEC_MODES: &[&str] = &["accept-edits", "auto", "plan"];

pub fn find_family(key: &str) -> Option<&'static ModelFamily> {
    MODEL_FAMILIES.iter().find(|f| f.key.eq_ignore_ascii_case(key))
}

pub fn find_variant_by_model(id: &str) -> Option<(&'static ModelFamily, &'static ModelVariant)> {
    for f in MODEL_FAMILIES {
        for v in f.variants {
            if v.id.eq_ignore_ascii_case(id) {
                return Some((f, v));
            }
        }
    }
    None
}

pub fn find_family_for_model(id: &str) -> Option<&'static ModelFamily> {
    find_variant_by_model(id).map(|(f, _)| f)
}

/// If `current_model` belongs to an effort-variant family and that family has a variant
/// matching `effort`, return its model ID so switching effort never drifts out of sync.
pub fn resolve_model_for_effort(current_model: &str, effort: &str) -> Option<&'static str> {
    let family = find_family_for_model(current_model)?;
    family
        .variants
        .iter()
        .find(|v| v.effort.map(|e| e.eq_ignore_ascii_case(effort)).unwrap_or(false))
        .map(|v| v.id)
}

pub fn model_label(id: &str) -> String {
    if let Some((_, v)) = find_variant_by_model(id) {
        return v.label.to_string();
    }
    id.to_string()
}

pub fn max_context_window(id: &str) -> u64 {
    if let Some((f, _)) = find_family_for_model(id).map(|f| (f, ())) {
        return f.max_context_window;
    }
    if id.to_ascii_lowercase().contains("claude") {
        200_000
    } else {
        1_000_000
    }
}

/// Some models encode effort directly in their model ID suffix (e.g. `-high`, `-medium`, `-low`, `-xhigh`).
pub fn model_has_embedded_effort(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.ends_with("-xhigh")
        || lower.ends_with("-high")
        || lower.ends_with("-medium")
        || lower.ends_with("-low")
}
