//! Quality presets.
//!
//! Spec: `10 Final Summary → Quality Presets`. Four tiers, auto-detected on
//! first launch, overridable per feature in Settings → Appearance.
//!
//! The tier is a *policy*, not a rendering mode: the UI reads
//! `effective_*()` and applies the result. That keeps the source of truth in
//! one place instead of scattered feature flags.

use serde::{Deserialize, Serialize};

/// Coarse capability bucket, ordered from lightest to heaviest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    Performance,
    Balanced,
    High,
    Ultra,
}

impl QualityTier {
    pub fn from_score(score: u8) -> Self {
        match score {
            0 | 1 => QualityTier::Performance,
            2 => QualityTier::Balanced,
            3 => QualityTier::High,
            _ => QualityTier::Ultra,
        }
    }

    /// One step down, for the auto-degrade path. `Performance` cannot go
    /// lower.
    pub fn prev(self) -> Option<Self> {
        match self {
            QualityTier::Ultra => Some(QualityTier::High),
            QualityTier::High => Some(QualityTier::Balanced),
            QualityTier::Balanced => Some(QualityTier::Performance),
            QualityTier::Performance => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            QualityTier::Performance => "Performance",
            QualityTier::Balanced => "Balanced",
            QualityTier::High => "High",
            QualityTier::Ultra => "Ultra",
        }
    }
}

/// Coil request size for artwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageQuality {
    Low,
    Medium,
    High,
    Ultra,
}

impl ImageQuality {
    pub fn max_px(self) -> u32 {
        match self {
            ImageQuality::Low => 250,
            ImageQuality::Medium => 500,
            ImageQuality::High => 1000,
            ImageQuality::Ultra => 3000,
        }
    }
}

/// Animation budget. `Instant` is what the Reduce Motion toggle forces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimationLevel {
    Instant,
    Reduced,
    Full,
}

/// Tier plus optional per-feature overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityConfig {
    pub tier: QualityTier,
    pub auto_detected: bool,
    pub frosted_glass: Option<bool>,
    pub visualizer: Option<bool>,
    pub parallax: Option<bool>,
    pub image_quality: Option<ImageQuality>,
    pub animations: Option<AnimationLevel>,
}

impl QualityConfig {
    pub fn new(tier: QualityTier) -> Self {
        Self {
            tier,
            auto_detected: false,
            frosted_glass: None,
            visualizer: None,
            parallax: None,
            image_quality: None,
            animations: None,
        }
    }

    pub fn effective_frosted_glass(&self) -> bool {
        self.frosted_glass.unwrap_or(matches!(
            self.tier,
            QualityTier::Balanced | QualityTier::High | QualityTier::Ultra
        ))
    }

    pub fn effective_visualizer(&self) -> bool {
        self.visualizer
            .unwrap_or(matches!(self.tier, QualityTier::High | QualityTier::Ultra))
    }

    pub fn effective_parallax(&self) -> bool {
        self.parallax
            .unwrap_or(matches!(self.tier, QualityTier::High | QualityTier::Ultra))
    }

    pub fn effective_image_max_px(&self) -> u32 {
        self.image_quality.map(ImageQuality::max_px).unwrap_or(match self.tier {
            QualityTier::Performance => 250,
            QualityTier::Balanced => 500,
            QualityTier::High => 1000,
            QualityTier::Ultra => 3000,
        })
    }

    pub fn effective_cache_mb(&self) -> u32 {
        match self.tier {
            QualityTier::Performance => 50,
            QualityTier::Balanced => 150,
            QualityTier::High => 300,
            QualityTier::Ultra => 500,
        }
    }

    /// Animation duration handed to Compose. `0` means the Reduce Motion
    /// path: no tween, no stagger.
    pub fn effective_animation_ms(&self) -> u32 {
        match self.animations {
            Some(AnimationLevel::Instant) => 0,
            Some(AnimationLevel::Reduced) => 150,
            _ => match self.tier {
                QualityTier::Performance => 0,
                QualityTier::Balanced => 250,
                QualityTier::High => 300,
                QualityTier::Ultra => 400,
            },
        }
    }

    pub fn effective_max_shelves(&self) -> u32 {
        match self.tier {
            QualityTier::Performance => 4,
            QualityTier::Balanced => 8,
            QualityTier::High => 12,
            QualityTier::Ultra => u32::MAX,
        }
    }

    pub fn effective_concurrent_tasks(&self) -> u32 {
        match self.tier {
            QualityTier::Performance => 2,
            QualityTier::Balanced => 4,
            QualityTier::High => 6,
            QualityTier::Ultra => 8,
        }
    }

    /// Duration of a stream URL in the cache. Performance is deliberately
    /// shorter: re-resolving costs bandwidth but keeps a small cache.
    pub fn effective_stream_cache_hours(&self) -> u64 {
        match self.tier {
            QualityTier::Performance => 2,
            QualityTier::Balanced => 4,
            QualityTier::High => 4,
            QualityTier::Ultra => 6,
        }
    }
}

/// Detect the starting tier from device facts.
///
/// This is intentionally a pure function: the platform layer supplies RAM,
/// core count and GPU availability, so the decision is testable without
/// touching the machine running the test.
#[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
pub fn detect_tier(ram_gb: u64, cpu_cores: usize, has_gpu: bool) -> QualityTier {
    let cores = cpu_cores as u64;
    let kind = |ram: u64, cores: u64, gpu: bool| {
        if ram >= 16 && cores >= 8 && gpu {
            QualityTier::Ultra
        } else if ram >= 8 && cores >= 6 {
            QualityTier::High
        } else if ram >= 4 && cores >= 4 {
            QualityTier::Balanced
        } else {
            QualityTier::Performance
        }
    };

    // The first rule mirrors the Windows spec. Android flagships (12 GB) land
    // on High rather than Ultra, matching the mobile table.
    if ram_gb >= 16 && cores >= 8 && has_gpu {
        QualityTier::Ultra
    } else {
        kind(ram_gb, cores, has_gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tiers_from_device_facts() {
        assert_eq!(detect_tier(32, 16, true), QualityTier::Ultra);
        assert_eq!(detect_tier(12, 8, true), QualityTier::High);
        assert_eq!(detect_tier(6, 4, false), QualityTier::Balanced);
        assert_eq!(detect_tier(2, 2, false), QualityTier::Performance);
    }

    #[test]
    fn override_beats_tier() {
        let mut config = QualityConfig::new(QualityTier::Performance);
        assert!(!config.effective_frosted_glass());
        assert!(!config.effective_visualizer());

        config.frosted_glass = Some(true);
        assert!(config.effective_frosted_glass());
        // Untouched features still follow the tier.
        assert!(!config.effective_visualizer());
    }

    #[test]
    fn reduce_motion_forces_instant() {
        let mut config = QualityConfig::new(QualityTier::Ultra);
        assert_eq!(config.effective_animation_ms(), 400);
        config.animations = Some(AnimationLevel::Instant);
        assert_eq!(config.effective_animation_ms(), 0);
    }

    #[test]
    fn degrade_stops_at_performance() {
        assert_eq!(QualityTier::Ultra.prev(), Some(QualityTier::High));
        assert_eq!(QualityTier::High.prev(), Some(QualityTier::Balanced));
        assert_eq!(QualityTier::Balanced.prev(), Some(QualityTier::Performance));
        assert_eq!(QualityTier::Performance.prev(), None);
    }
}
