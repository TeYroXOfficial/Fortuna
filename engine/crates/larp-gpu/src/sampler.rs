//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            // Tequila 94e3ef8: leave LARP_MIP_BIAS to the shared host policy.
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso {
                raised_anisotropy(reduction, self.anisotropy.clamp(1, 16), anisotropy_floor())
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            // Without a mip filter the console samples mip 0 only.
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

/// The anisotropy of a sampler the title made anisotropic: at least `floor`
/// (0: the title's own) where it filters plainly (`reduction` 0), not where
/// it compares or takes a minimum or maximum. After VIctory Bogdy's
/// anisotropy floor (v2.4.0, `BOGDY_ANISOTROPY`).
fn raised_anisotropy(reduction: u32, anisotropy: u32, floor: u32) -> u32 {
    if reduction != 0 || floor == 0 { anisotropy } else { anisotropy.max(floor).min(16) }
}

/// `LARP_ANISOTROPY`: the least anisotropy of the samplers the title makes
/// anisotropic, 2 to 16 (an `x` after the number is taken); unset, `title`,
/// `off` or `0` (or any other text), the title's own. Read once. From
/// clancy-larp 305adda and 7e77c9c.
fn anisotropy_floor() -> u32 {
    static FLOOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FLOOR.get_or_init(|| {
        let floor = anisotropy_asked(std::env::var("LARP_ANISOTROPY").ok().as_deref());
        tracing::info!(floor, "samplers: the title's anisotropic samplers filter with at least this (0: the title's own; LARP_ANISOTROPY)");
        floor
    })
}

/// The least anisotropy `text` asks for (0, unset: the title's own).
fn anisotropy_asked(text: Option<&str>) -> u32 {
    let Some(text) = text else { return 0 };
    text.trim().trim_end_matches(['x', 'X']).parse::<u32>().ok().filter(|n| (2..=16).contains(n)).unwrap_or(0)
}

#[test]
fn the_title_s_plain_anisotropic_samplers_filter_with_at_least_the_floor() {
    assert_eq!(anisotropy_asked(None), 0);
    assert_eq!(anisotropy_asked(Some("8x")), 8);
    assert_eq!(anisotropy_asked(Some("16")), 16);
    assert_eq!(anisotropy_asked(Some(" 4 ")), 4);
    for off in ["title", "off", "0", "1", "17", ""] {
        assert_eq!(anisotropy_asked(Some(off)), 0, "{off}");
    }
    assert_eq!(raised_anisotropy(0, 2, 16), 16);
    assert_eq!(raised_anisotropy(0, 16, 8), 16);
    assert_eq!(raised_anisotropy(0, 4, 0), 4);
    // Comparison (1), minimum (2) and maximum (3) keep the title's.
    for reduction in 1..=3 {
        assert_eq!(raised_anisotropy(reduction, 2, 16), 2);
    }
}

/// `LARP_SECONDARY_MIP_BIAS`: include the console's secondary sampler LOD bias
/// (word 12) when building host samplers. Defaults on; `0` / `off` disables it
/// for matched visual comparisons.
fn secondary_bias_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_SECONDARY_MIP_BIAS", "secondary sampler mip bias")
}

/// How far a negative secondary bias is eased toward 0 (`LARP_TEXTURE_BIAS`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Easing {
    /// [`auto_easing`] of the title's own bias.
    Auto,
    /// This many levels, 0 to 2; 0 keeps the title's bias.
    Fixed(f32),
}

/// `LARP_TEXTURE_BIAS` as read: unset, empty, `auto` or unreadable is
/// [`Easing::Auto`]; `off` is none; a number is that much, within 0 to 2.
fn parse_easing(value: Option<&str>) -> Easing {
    let Some(value) = value.map(str::trim) else {
        return Easing::Auto;
    };
    if ["off", "false", "no"]
        .iter()
        .any(|w| value.eq_ignore_ascii_case(w))
    {
        return Easing::Fixed(0.0);
    }
    match value.parse::<f32>() {
        Ok(v) if v.is_finite() => Easing::Fixed(v.clamp(0.0, 2.0)),
        _ => Easing::Auto,
    }
}

/// `LARP_TEXTURE_BIAS`: the title puts its upscaler's bias in the secondary
/// word (`log2(scale) - 1`), which samples fine patterns with shimmer and
/// moire. A negative one is eased toward 0 (never past it): automatically
/// by default, or by a fixed 0 to 2 levels; `0` or `off` keeps the title's
/// bias. From larp-more-better v0.6.3 and vodka-rdna (GPL-3.0-or-later).
fn easing() -> Easing {
    static EASING: std::sync::OnceLock<Easing> = std::sync::OnceLock::new();
    *EASING.get_or_init(|| {
        let easing = parse_easing(std::env::var("LARP_TEXTURE_BIAS").ok().as_deref());
        tracing::info!(
            ?easing,
            "samplers: the upscaler's texture bias easing (LARP_TEXTURE_BIAS)"
        );
        easing
    })
}

/// The least the automatic easing gives: Quality's.
const QUALITY_EASING: f32 = 0.58;

/// The automatic easing for the title's upscaler bias `secondary`. As
/// `log2(scale) - 1`, `-(secondary + 1)` is how many levels the render size
/// is under the output's: eased one for one up to one level, then gently,
/// and never under [`QUALITY_EASING`], so native anti-aliasing and Ultra
/// Quality sample no sharper than Quality does.
fn auto_easing(secondary: f32) -> f32 {
    let x = (-(secondary + 1.0)).max(0.0);
    let v = if x <= 1.0 {
        x
    } else {
        1.0 + (x - 1.0) * (0.25 / 0.585)
    };
    ((v * 100.0).round() / 100.0).max(QUALITY_EASING)
}

/// A negative `secondary` eased toward 0 by `easing`; any other as it is.
fn eased(secondary: f32, easing: Easing) -> f32 {
    if secondary >= 0.0 {
        return secondary;
    }
    let by = match easing {
        Easing::Auto => auto_easing(secondary),
        Easing::Fixed(v) => v,
    };
    (secondary + by).min(0.0)
}

/// Secondary bias is signed 1.4. Combine the title fields before the
/// shared host policy runs, preserving a lone primary (including -0).
fn level_bias(primary: f32, secondary: f32, use_secondary: bool, easing: Easing) -> f32 {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let primary = finite(primary);
    let secondary = if use_secondary {
        eased(finite(secondary).clamp(-2.0, 31.0 / 16.0), easing)
    } else {
        0.0
    };
    let sum = if secondary == 0.0 { primary } else { primary + secondary };
    sum.clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn secondary_lod_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("LARP_SECONDARY_LOD_BIAS").is_none_or(|v| v != "0"))
}

pub(crate) fn secondary_lod_present(words: &[u32; 27]) -> bool {
    let secondary = f32::from_bits(words[12]);
    secondary_lod_enabled() && secondary.is_finite() && secondary != 0.0
}

fn combined_lod(first: f32, secondary: f32) -> f32 {
    let first = if first.is_finite() { first } else { 0.0 };
    let secondary = if secondary.is_finite() { secondary.clamp(-2.0, 31.0 / 16.0) } else { 0.0 };
    let result = if secondary == 0.0 { first } else { first + secondary };
    result.clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

#[test]
fn peer_secondary_lod_bounds_and_signed_zero() {
    assert_eq!(combined_lod(0.0, -1.585), -1.585);
    assert_eq!(combined_lod(0.5, -1.5), -1.0);
    assert_eq!(combined_lod(0.0, -20.0), -2.0);
    assert_eq!(combined_lod(0.0, 20.0), 31.0 / 16.0);
    assert_eq!(combined_lod(-0.0, 0.0).to_bits(), (-0.0f32).to_bits());
    assert_eq!(combined_lod(f32::NAN, 1.0), 1.0);
    assert_eq!(combined_lod(0.5, f32::INFINITY), 0.5);
    assert_eq!(combined_lod(15.0, 1.0), D3D12_MIP_LOD_BIAS_MAX);
}

pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: level_bias(f(11), f(12), secondary_bias_enabled() || secondary_lod_present(words), easing()),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_bias_words_before_host_policy() {
        for (primary, secondary, expected) in [
            (0.0f32, -1.5f32, -1.5f32),
            (-0.25, -2.0, -2.25),
            (-0.0, -0.0, -0.0),
            (1.0, 31.0 / 16.0, 2.9375),
            (1.0, 3.0, 2.9375),
            (f32::NAN, -4.0, -2.0),
            (0.5, f32::INFINITY, 0.5),
            (f32::NEG_INFINITY, f32::NAN, 0.0),
            (15.0, 1.0, D3D12_MIP_LOD_BIAS_MAX),
            (-15.0, -2.0, D3D12_MIP_LOD_BIAS_MIN),
            (f32::MAX, 0.0, D3D12_MIP_LOD_BIAS_MAX),
        ] {
            assert_eq!(level_bias(primary, secondary, true, Easing::Fixed(0.0)).to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn the_upscalers_bias_is_eased_toward_zero() {
        // Scales: Quality (2/3), Balanced (0.58), native (1), 0.58, Performance
        // (1/2), Ultra Performance (1/3).
        assert_eq!(auto_easing((2.0f32 / 3.0).log2() - 1.0), QUALITY_EASING);
        assert_eq!(auto_easing(-1.585), 0.59);
        assert_eq!(auto_easing(-1.0), QUALITY_EASING);
        assert_eq!(auto_easing(-1.79), 0.79);
        assert_eq!(auto_easing(-2.0), 1.0);
        assert_eq!(auto_easing(-2.585), 1.25);
        assert!((level_bias(0.0, -1.585, true, Easing::Auto) - -0.995).abs() < 1e-5);
        assert_eq!(level_bias(0.0, -2.0, true, Easing::Auto), -1.0);
        assert_eq!(level_bias(0.25, -2.0, true, Easing::Fixed(0.5)), -1.25);
        // Never past 0, and a positive secondary is left alone.
        assert_eq!(level_bias(0.0, -0.5, true, Easing::Fixed(1.25)), 0.0);
        assert_eq!(level_bias(0.0, 0.5, true, Easing::Auto), 0.5);
        assert_eq!(
            level_bias(-0.25, 0.0, true, Easing::Auto).to_bits(),
            (-0.25f32).to_bits()
        );
    }

    #[test]
    fn native_and_ultra_quality_sample_no_sharper_than_quality() {
        // The level sampled relative to the output's own.
        let on_screen = |scale: f32| {
            let secondary = scale.log2() - 1.0;
            level_bias(0.0, secondary, true, Easing::Auto) - scale.log2()
        };
        let quality = on_screen(2.0 / 3.0);
        assert!((quality - -0.42).abs() < 0.01, "{quality}");
        for scale in [1.0, 0.77, 0.7] {
            assert!((on_screen(scale) - quality).abs() < 0.01, "{scale}");
        }
        assert!(on_screen(0.5) > quality);
    }

    #[test]
    fn the_texture_bias_switch_reads_auto_or_an_easing() {
        for auto in [
            None,
            Some(""),
            Some("auto"),
            Some("AUTO"),
            Some("nonsense"),
            Some("NaN"),
        ] {
            assert_eq!(parse_easing(auto), Easing::Auto, "{auto:?}");
        }
        assert_eq!(parse_easing(Some("off")), Easing::Fixed(0.0));
        assert_eq!(parse_easing(Some("0")), Easing::Fixed(0.0));
        assert_eq!(parse_easing(Some(" 0.75 ")), Easing::Fixed(0.75));
        assert_eq!(parse_easing(Some("5")), Easing::Fixed(2.0));
        assert_eq!(parse_easing(Some("-1")), Easing::Fixed(0.0));
    }

    #[test]
    fn disabled_secondary_bias_ignores_word_12_and_preserves_primary() {
        assert_eq!(level_bias(0.0, -1.5, false, Easing::Auto).to_bits(), 0.0f32.to_bits());
        assert_eq!(level_bias(-0.0, -1.5, false, Easing::Auto).to_bits(), (-0.0f32).to_bits());
        assert_eq!(level_bias(-0.25, -2.0, false, Easing::Auto).to_bits(), (-0.25f32).to_bits());
        assert_eq!(level_bias(f32::NAN, -2.0, false, Easing::Auto).to_bits(), 0.0f32.to_bits());
    }

    #[test]
    fn console_passes_title_bias_to_the_shared_policy_unchanged() {
        let mut words = [0; 27];
        words[10] = 8.0f32.to_bits();
        for filters in [[1, 1, 2], [3, 3, 2], [0, 0, 1], [1, 1, 0]] {
            words[1..=3].copy_from_slice(&filters);
            for bias in [-1.5f32, -0.0, 0.5] {
                words[11] = bias.to_bits();
                assert_eq!(console(&words).MipLODBias.to_bits(), words[11]);
            }
        }
    }
}
