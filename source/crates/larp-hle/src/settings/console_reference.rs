// SPDX-License-Identifier: GPL-3.0-or-later
//! Trial 276. User-supplied comparison chart 65184_11797591075305.jpeg.
//! These are reference profiles, not verified console internals. Apply only
//! title fields in memory after the normal file read. Keep normal title clamps,
//! F10's queued changes and the original settings file intact.
use super::{Kind, Opt, Pick, Target, parse};

// Series S, Series X / PS5, PS5 Pro. No global renderer or provider options.
// The title exposes quality level zero as Low for the two RT shadow fields.
// The distant-light switch is a real boolean. Do not turn off hardware RT.
const ROWS: &[(&str, [&str; 3])] = &[
    ("global_illumination_quality", ["medium", "medium", "high"]),
    ("directional_shadow_quality", ["medium", "high", "low"]),
    ("local_shadow_quality", ["low", "high", "low"]),
    ("texture_quality", ["medium", "high", "high"]),
    ("tessellation", ["low", "high", "high"]),
    ("bvh_quality", ["low", "high", "ultra"]),
    ("rt_directional_shadows", ["low", "low", "high"]),
    ("rt_local_shadows", ["low", "low", "high"]),
    ("rt_lod_light_shadows", ["off", "off", "on"]),
    ("shadow_alpha_shadow_quality", ["low", "medium", "high"]),
    ("shadow_alpha_tinted_shadows", ["off", "on", "on"]),
    ("shadow_grass_shadows", ["low", "medium", "medium"]),
    ("tree_quality", ["low", "medium", "medium"]),
    ("imposter_quality", ["low", "medium", "medium"]),
    ("texture_streaming_quality", ["low", "medium", "medium"]),
    ("timecycle_quality", ["low", "medium", "medium"]),
    ("decoration_resolution_shift", ["1", "0", "0"]),
    ("grass_lod", ["0.8", "default", "default"]),
    ("manual_mip_bias", ["-1.5", "default", "default"]),
    ("hair_gpu_memory_budget", ["low", "high", "high"]),
    ("hair_simulation_quality", ["low", "high", "high"]),
    ("motion_blur_scale", ["default", "default", "1.5"]),
    ("motion_blur_limit", ["16", "16", "16"]),
    ("vehicle_max_texture_quality", ["medium", "ultra", "ultra"]),
    ("vehicle_hd_count", ["0", "2", "2"]),
    ("weapon_max_texture_quality", ["low", "medium", "medium"]),
    ("volumetrics_lighting_quality", ["low", "medium", "medium"]),
    ("water_simulation_quality", ["medium", "high", "high"]),
    ("water_surface_wave_sim_quality", ["medium", "high", "high"]),
    ("water_tessellation_quality", ["low", "default", "default"]),
];

struct Edit {
    slot: usize,
    pick: Pick,
    exact: Option<f64>,
    text: &'static str,
}

fn resolve(opts: &[Opt], name: &str) -> Option<Vec<Edit>> {
    let col = match name {
        "series-s" => 0,
        "x-ps5" => 1,
        "ps5-pro" => 2,
        _ => return None,
    };
    let mut edits = Vec::with_capacity(ROWS.len());
    for &(key, values) in ROWS {
        let slot = opts.iter().position(|o| o.def.key == key)?;
        let o = &opts[slot];
        let Target::Field { kind, .. } = o.def.target else {
            return None;
        };
        if o.env.is_some() || edits.iter().any(|e: &Edit| e.slot == slot) {
            return None;
        }
        let text = values[col];
        // These two chart values sit between F10 choices. Use only the
        // exact in-range launch constants on the corresponding float fields.
        // Never widen the file parser or persist a rounded value.
        let exact = match (key, kind, text) {
            ("grass_lod", Kind::F32, "0.8") => Some(0.8),
            ("manual_mip_bias", Kind::F32, "-1.5") => Some(-1.5),
            _ => None,
        };
        let pick = if let Some(v) = exact {
            if !o.def.choices.iter().any(|c| c.value < v)
                || !o.def.choices.iter().any(|c| c.value > v)
            {
                return None;
            }
            None
        } else {
            parse(o.def, text)?
        };
        edits.push(Edit {
            slot,
            pick,
            exact,
            text,
        });
    }
    Some(edits)
}

fn apply(opts: &mut [Opt], name: &str) -> Option<String> {
    let edits = resolve(opts, name)?;
    let mut report = Vec::with_capacity(edits.len());
    for e in edits {
        let o = &mut opts[e.slot];
        o.running = e.pick;
        o.wanted = e.pick;
        o.launch_value = e.exact;
        report.push(format!("{}={}", o.def.key, e.text));
    }
    Some(report.join(", "))
}

pub(super) fn startup(opts: &mut [Opt]) {
    let Ok(name) = std::env::var("JJAM_RDNA_CONSOLE_REFERENCE") else {
        return;
    };
    match apply(opts, &name) {
        Some(report) => {
            println!("settings       RDNA console reference {name} requested: {report}")
        }
        None => tracing::warn!("RDNA console reference rejected, retaining the file profile"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::SETTINGS;
    use super::*;

    fn options() -> Vec<Opt> {
        SETTINGS
            .iter()
            .map(|def| Opt {
                def,
                wanted: Some(0),
                running: Some(0),
                launch_value: None,
                queued: None,
                title: None,
                env: None,
            })
            .collect()
    }
    fn value(opts: &[Opt], key: &str) -> Option<f64> {
        opts.iter().find(|o| o.def.key == key).unwrap().written()
    }

    #[test]
    fn rdna_console_reference_validates_all_fields_and_leaves_providers_untouched() {
        for (name, gi, bvh, lod) in [
            ("series-s", 1., 0., 0.),
            ("x-ps5", 1., 2., 0.),
            ("ps5-pro", 2., 3., 1.),
        ] {
            let mut opts = options();
            assert_eq!(apply(&mut opts, name).unwrap().split(", ").count(), 30);
            assert_eq!(value(&opts, "global_illumination_quality"), Some(gi));
            assert_eq!(value(&opts, "bvh_quality"), Some(bvh));
            assert_eq!(value(&opts, "rt_lod_light_shadows"), Some(lod));
            for o in &opts {
                if !ROWS.iter().any(|&(key, _)| key == o.def.key) {
                    assert_eq!(o.running, Some(0));
                    assert_eq!(o.wanted, Some(0));
                    assert!(o.launch_value.is_none());
                }
            }
        }
    }

    #[test]
    fn rdna_console_reference_exact_intervals_and_title_defaults() {
        let mut opts = options();
        apply(&mut opts, "series-s").unwrap();
        assert_eq!(value(&opts, "grass_lod"), Some(0.8));
        assert_eq!(value(&opts, "manual_mip_bias"), Some(-1.5));
        apply(&mut opts, "ps5-pro").unwrap();
        assert_eq!(value(&opts, "motion_blur_scale"), Some(1.5));
        assert_eq!(value(&opts, "motion_blur_limit"), Some(16.0));
        apply(&mut opts, "x-ps5").unwrap();
        for k in [
            "motion_blur_scale",
            "water_tessellation_quality",
            "grass_lod",
            "manual_mip_bias",
        ] {
            assert_eq!(value(&opts, k), None);
        }
        for k in ["rt_directional_shadows", "rt_local_shadows"] {
            assert_eq!(value(&opts, k), Some(0.0));
        }
    }

    #[test]
    fn rdna_console_reference_unknown_or_partial_is_atomic() {
        let mut opts = options();
        assert!(apply(&mut opts, "default").is_none());
        opts.retain(|o| o.def.key != "water_tessellation_quality");
        assert!(apply(&mut opts, "series-s").is_none());
        assert!(
            opts.iter()
                .all(|o| o.running == Some(0) && o.launch_value.is_none())
        );
    }
}
