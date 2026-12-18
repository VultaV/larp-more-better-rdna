// SPDX-License-Identifier: GPL-3.0-or-later
// One launch-only graphics choice. No swapchain, vendor or console SKU switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Baseline,
    S,
    X,
    Pro,
}
pub const PRESETS: [Preset; 4] = [Preset::Baseline, Preset::S, Preset::X, Preset::Pro];
impl Preset {
    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::Baseline => None,
            Self::S => Some("series-s"),
            Self::X => Some("x-ps5"),
            Self::Pro => Some("ps5-pro"),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Baseline => "Baseline 274",
            Self::S => "Series S",
            Self::X => "Series X / PS5",
            Self::Pro => "PS5 Pro",
        }
    }
    pub fn summary(self) -> [(&'static str, &'static str); 4] {
        let (gi, shadow, rt, bvh) = match self {
            Self::Baseline => (
                "High / High",
                "High / High",
                "Low / Game default",
                "Ultra / High",
            ),
            Self::S => (
                "Medium / Medium",
                "Medium / Low",
                "Low / Low",
                "Low / Medium",
            ),
            Self::X => ("Medium / High", "High / High", "Low / Low", "High / High"),
            Self::Pro => ("High / High", "Low / Low", "High / High", "Ultra / High"),
        };
        [
            ("GI / textures", gi),
            ("Sun / local shadows", shadow),
            ("RT sun / local shadows", rt),
            ("BVH / water simulation", bvh),
        ]
    }
    pub fn note(self) -> &'static str {
        match self {
            Self::Baseline => {
                "Uses the original 274 graphics settings. Choose a console reference for this launch only."
            }
            Self::S | Self::X => {
                "RT shadow Off is approximated with Low. Distant light shadows are off. Hardware RT stays on."
            }
            Self::Pro => {
                "The engine may limit the requested RT shadows and tree detail to prevent rendering errors."
            }
        }
    }
}
