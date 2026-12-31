//! How the closed sets of names are spelled in tables and in error messages.

use halbrand_anor::{
    AssessmentState, ClockDomain, InputMode, LabelSource, PhysicalUnit, PlannedRole, QualityFlag,
    SourceGranularity, TerminalStatus,
};
use halbrand_westfold::SplitRole;

/// A value that has one of a few fixed names.
pub trait Named: Copy + 'static {
    /// Every value.
    const ALL: &'static [Self];

    /// The name, as tables and messages write it.
    fn name(self) -> &'static str;

    /// The value with this name, if there is one.
    #[must_use]
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|one| one.name() == name)
    }
}

macro_rules! named {
    ($($type:ident { $($variant:ident = $name:literal),+ $(,)? })+) => {$(
        impl Named for $type {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }
    )+};
}

named! {
    PlannedRole {
        Known = "known",
        Outsider = "outsider",
        Enrolled = "enrolled",
        Nonmate = "nonmate",
    }
    TerminalStatus {
        Completed = "completed",
        TimedOut = "timed_out",
        Interrupted = "interrupted",
        Failed = "failed",
        NoAction = "no_action",
    }
    AssessmentState {
        Issued = "issued",
        Abstain = "abstain",
        Insufficient = "insufficient",
        Unsupported = "unsupported",
        Degraded = "degraded",
    }
    ClockDomain {
        ServiceAvailability = "service_availability",
        MappedCrossClock = "mapped_cross_clock",
        StepOrder = "step_order",
        DeviceMonotonic = "device_monotonic",
    }
    PhysicalUnit {
        Count = "count",
        Milliseconds = "milliseconds",
        Ratio = "ratio",
        Dimensionless = "dimensionless",
        BooleanFlag = "boolean_flag",
        Pixels = "pixels",
        ScrollDelta = "scroll_delta",
    }
    InputMode {
        MouseKeyboard = "mouse_keyboard",
        Touch = "touch",
        Pen = "pen",
        Assisted = "assisted",
        Programmatic = "programmatic",
        Unknown = "unknown",
    }
    SourceGranularity {
        EventStream = "event_stream",
        SummaryOnly = "summary_only",
    }
    LabelSource {
        VerifiedLab = "verified_lab",
        SelfDeclared = "self_declared",
        Inferred = "inferred",
    }
    QualityFlag {
        PrivacyBoundary = "privacy_boundary",
        PrivacyInterruption = "privacy_interruption",
        CollectionGap = "collection_gap",
        SegmentReset = "segment_reset",
        AutomatedInsert = "automated_insert",
        CompositionSpan = "composition_span",
    }
    SplitRole {
        Fit = "fit",
        Selection = "selection",
        Calibration = "calibration",
        Test = "test",
        OutsiderDev = "outsider_dev",
        OutsiderCalibration = "outsider_calibration",
        OutsiderTest = "outsider_test",
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use serde::Serialize;

    use super::*;

    fn same_as_in_json<T: Named + Serialize + PartialEq + Debug>() {
        for one in T::ALL {
            assert_eq!(serde_json::to_value(one).unwrap(), one.name());
            assert_eq!(T::from_name(one.name()).as_ref(), Some(one));
        }
        assert_eq!(T::from_name("nothing"), None);
    }

    #[test]
    fn tables_and_json_use_the_same_names() {
        same_as_in_json::<PlannedRole>();
        same_as_in_json::<TerminalStatus>();
        same_as_in_json::<AssessmentState>();
        same_as_in_json::<ClockDomain>();
        same_as_in_json::<PhysicalUnit>();
        same_as_in_json::<InputMode>();
        same_as_in_json::<SourceGranularity>();
        same_as_in_json::<LabelSource>();
        same_as_in_json::<QualityFlag>();
        same_as_in_json::<SplitRole>();
    }
}
