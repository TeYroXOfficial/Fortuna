//! What makes the picture now, for the performance panel (F9) and the
//! settings menu (F10): the upscaler that answers (its version and the
//! render width's share of the output's), the render and output sizes,
//! frame generation, and AMD Anti-Lag 2 where the card can have it.

/// A snapshot of the picture's path, cheap enough for every refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// "FSR 4.0", "DLSS", "XeSS 2.1", "Game TAAU".
    pub upscaler: String,
    /// Render width over output width, percent, once a dispatch was seen.
    pub share: Option<u32>,
    /// Render width and height, output width and height.
    pub sizes: Option<[u32; 4]>,
    /// "FSR x2" while frames are generated.
    pub frame_gen: Option<String>,
    /// Anti-Lag 2's word ("on", "off", "paused", "stopped") and whether it
    /// works now; none where the card cannot have it.
    pub anti_lag: Option<(&'static str, bool)>,
}

/// The picture's path as it stands now.
pub fn summary() -> Summary {
    let (upscaler, share) = crate::dlss::overlay_upscaler();
    let sizes = share.and(crate::dlss::dispatch_sizes());
    let frame_gen = match crate::xefg::status() {
        Some((_, shown)) => Some(format!("XeSS x{shown}")),
        None => {
            let each = crate::dlssfg::generated_each();
            (each > 0).then(|| format!("{} x{}", crate::dlssfg::running().map_or("FG", |g| g.name()), each + 1))
        }
    };
    Summary { upscaler, share, sizes, frame_gen, anti_lag: crate::antilag::overlay_state() }
}

impl Summary {
    /// The upscaler and its share: "FSR 4.0 77%", "DLSS native".
    pub fn upscaler_text(&self) -> String {
        match self.share {
            Some(share) if share >= 99 => format!("{} native", self.upscaler),
            Some(share) => format!("{} {share}%", self.upscaler),
            None => self.upscaler.clone(),
        }
    }

    /// Whether the layer's own upscaler answers (not the title's TAAU).
    pub fn ours(&self) -> bool {
        self.share.is_some() || self.upscaler != "Game TAAU"
    }

    /// "1972x1109 \u{2192} 2560x1440".
    pub fn sizes_text(&self) -> Option<String> {
        self.sizes.map(|[rw, rh, ow, oh]| format!("{rw}x{rh} \u{2192} {ow}x{oh}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(share: Option<u32>) -> Summary {
        Summary { upscaler: "FSR 4.0".into(), share, sizes: Some([1972, 1109, 2560, 1440]), frame_gen: None, anti_lag: None }
    }

    #[test]
    fn upscaler_text_names_the_share_or_native() {
        assert_eq!(with(Some(77)).upscaler_text(), "FSR 4.0 77%");
        assert_eq!(with(Some(100)).upscaler_text(), "FSR 4.0 native");
        assert_eq!(with(None).upscaler_text(), "FSR 4.0");
        assert_eq!(with(None).sizes_text().unwrap(), "1972x1109 \u{2192} 2560x1440");
    }
}
