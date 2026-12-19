//! Probe policy for GPUs without inline queries. Shader identities and the
//! material-list workaround are from larp 50fdc69 and skuza-oss/vodka #3805.
//! Classify once per program. A miss still writes values to the title's
//! resources on Tier 1.0. Observe these passes without cancelling dispatches.
use super::{HostList, note_pass};
use std::sync::Once;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProbeWork {
    Normal,
    Primary,
    PrimaryGather,
    Irradiance,
    Distant,
    MaterialTiles,
}

impl ProbeWork {
    pub(crate) fn classify(hash: &str) -> Self {
        match hash {
            "3592426e3e9142d8" => Self::PrimaryGather,
            // RegisterAllocationRequests and UpdateVirtualTable.
            "14264103296aa43a" | "715da27a0501263f" => Self::Primary,
            "e07a678d3f79d4cd" | "5ff1c28eb25904c0" | "b58eb3ca6ee46427" | "f607780aa8e502d0"
            | "a53a7977fe762268" => Self::Irradiance,
            "a1b20bc47e3c9597" | "17829ac71aab4e8d" | "e8c962358d862e3f" | "afeea48bbb9913ad" => {
                Self::Distant
            }
            "bad01f53f53248e5" => Self::MaterialTiles,
            _ => Self::Normal,
        }
    }

    fn selected(self, fallback: bool) -> Self {
        if fallback { self } else { Self::Normal }
    }

    pub(crate) fn active(self) -> Self {
        if self == Self::Normal {
            return self;
        }
        self.selected(super::on())
    }

    pub(crate) fn finish(self, list: &HostList) {
        self.order_tiles(list);
        static GATHER: Once = Once::new();
        static PRIMARY: Once = Once::new();
        static IRRADIANCE: Once = Once::new();
        static DISTANT: Once = Once::new();
        static MATERIAL: Once = Once::new();
        let first = match self {
            Self::Normal => return,
            Self::Primary => &PRIMARY,
            Self::PrimaryGather => &GATHER,
            Self::Irradiance => &IRRADIANCE,
            Self::Distant => &DISTANT,
            Self::MaterialTiles => &MATERIAL,
        };
        first.call_once(|| note_pass(format_args!("GTX {self:?} dispatched=true")));
    }

    pub(crate) fn order_tiles(self, list: &HostList) {
        // CS_MaterialTilesInitial consumes and publishes lists through
        // multiple UAVs. Order both sides of just that dispatch.
        if self == Self::MaterialTiles {
            // SAFETY: the caller is recording on the open compute/graphics list.
            unsafe { list.list.ResourceBarrier(&[crate::rt::uav_barrier()]) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ProbeWork as Work;

    #[test]
    fn track_fallback_writers_without_ordering_unrelated_passes() {
        for (kind, ids) in [
            (Work::PrimaryGather, &["3592426e3e9142d8"][..]),
            (Work::Primary, &["14264103296aa43a", "715da27a0501263f"][..]),
            (
                Work::Irradiance,
                &[
                    "e07a678d3f79d4cd",
                    "5ff1c28eb25904c0",
                    "b58eb3ca6ee46427",
                    "f607780aa8e502d0",
                    "a53a7977fe762268",
                ][..],
            ),
            (
                Work::Distant,
                &[
                    "a1b20bc47e3c9597",
                    "17829ac71aab4e8d",
                    "e8c962358d862e3f",
                    "afeea48bbb9913ad",
                ][..],
            ),
            (Work::MaterialTiles, &["bad01f53f53248e5"][..]),
        ] {
            for id in ids {
                let work = Work::classify(id);
                assert_eq!(work.selected(true), kind);
                assert_eq!(work.selected(false), Work::Normal);
            }
        }
        for id in [
            "a74a0746279f960d",
            "191ecaed66eea3b1",
            "909d7b7af414d9e0",
            "14264103296aa43b",
            "",
        ] {
            assert_eq!(Work::classify(id), Work::Normal);
        }
    }
}
