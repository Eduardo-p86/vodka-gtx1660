//! Probe policy for GPUs without inline queries. Shader identities and the
//! material-list workaround are from larp 50fdc69 and skuza-oss/vodka #3805.
//! Classify once per program. Only check the adapter when a candidate runs.
use super::{HostList, note_pass};
use std::sync::Once;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProbeWork {
    Normal,
    Primary,
    Irradiance,
    Distant,
    MaterialTiles,
}

impl ProbeWork {
    pub(crate) fn classify(hash: &str) -> Self {
        match hash {
            // RegisterAllocationRequests and UpdateVirtualTable. With no
            // hits to occlude sky, these seed interior glass and floors.
            "14264103296aa43a" | "715da27a0501263f" => Self::Primary,
            // The cache has no hit records from which to compute lighting.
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
        let work = self.selected(super::on());
        static PRIMARY: Once = Once::new();
        static IRRADIANCE: Once = Once::new();
        static DISTANT: Once = Once::new();
        static MATERIAL: Once = Once::new();
        let first = match work {
            Self::Normal => return work,
            Self::Primary => &PRIMARY,
            Self::Irradiance => &IRRADIANCE,
            Self::Distant => &DISTANT,
            Self::MaterialTiles => &MATERIAL,
        };
        first.call_once(|| note_pass(format_args!("GTX {work:?} skip={}", work.skip())));
        work
    }

    pub(crate) fn skip(self) -> bool {
        matches!(self, Self::Primary | Self::Irradiance | Self::Distant)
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
    fn skip_only_known_all_miss_work_on_fallback() {
        for id in [
            "14264103296aa43a",
            "715da27a0501263f",
            "a53a7977fe762268",
            "17829ac71aab4e8d",
        ] {
            assert!(Work::classify(id).selected(true).skip());
            assert_eq!(Work::classify(id).selected(false), Work::Normal);
        }
        for id in [
            "a74a0746279f960d",
            "191ecaed66eea3b1",
            "909d7b7af414d9e0",
            "14264103296aa43b",
            "",
        ] {
            assert_eq!(Work::classify(id).selected(true), Work::Normal);
        }
        let tiles = Work::classify("bad01f53f53248e5");
        assert_eq!(tiles.selected(true), Work::MaterialTiles);
        assert_eq!(tiles.selected(false), Work::Normal);
        assert!(!tiles.skip());
    }
}
