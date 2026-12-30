use halbrand_anor::{
    validate_observation, AnorError, AnorResult, ClockDomain, ObservationRecord, MAX_EXACT_INTEGER,
};
use serde::{Deserialize, Serialize};

use crate::replay::{IthilError, IthilResult};

/// Places one received batch of device events on the server's clock.
///
/// Both numbers count from the start of the trial, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchClock {
    /// What to add to a device time to get the server's.
    pub device_offset_ms: i64,
    /// When the batch arrived.
    pub received_ms: i64,
}

/// How far a wrong estimate may place an event before the start of its trial. An event that lies
/// even earlier was not part of the trial.
pub(crate) const START_TOLERANCE_MS: i64 = 1000;

/// Converts one received batch of `device_monotonic` events to the server's clock.
///
/// The offset is an estimate, so an event that would lie just before the start of the trial is
/// placed at the start, and one that would lie after its own arrival at its arrival. Each record
/// keeps its device time in `device_ms`. That is how replay recognises an event that was sent
/// again, even if the offset was estimated anew.
pub fn to_server_clock(
    records: Vec<ObservationRecord>,
    clock: BatchClock,
) -> IthilResult<Vec<ObservationRecord>> {
    check_arrival(clock.received_ms)?;
    records
        .into_iter()
        .map(|record| convert(record, clock))
        .collect()
}

fn check_arrival(received_ms: i64) -> AnorResult<()> {
    if (0..=MAX_EXACT_INTEGER).contains(&received_ms) {
        return Ok(());
    }
    Err(AnorError::InvalidSchemaCombination {
        detail: format!(
            "received_ms ({received_ms}) must count milliseconds from the start of the trial, \
             from 0 to {MAX_EXACT_INTEGER}"
        ),
    })
}

fn convert(record: ObservationRecord, clock: BatchClock) -> IthilResult<ObservationRecord> {
    if record.clock_domain != ClockDomain::DeviceMonotonic {
        return Err(IthilError::NotDeviceTime {
            trial_id: record.trial_id,
            stream_id: record.stream_id,
            seq: record.seq,
        });
    }
    validate_observation(&record)?;
    let device_ms = record.occurred_ms;
    let occurred_ms = device_ms.saturating_add(clock.device_offset_ms);
    if occurred_ms < -START_TOLERANCE_MS {
        return Err(IthilError::BeforeTrialStart {
            trial_id: record.trial_id,
            stream_id: record.stream_id,
            seq: record.seq,
            device_ms,
            device_offset_ms: clock.device_offset_ms,
        });
    }
    Ok(ObservationRecord {
        occurred_ms: occurred_ms.clamp(0, clock.received_ms),
        available_ms: clock.received_ms,
        device_ms: Some(device_ms),
        clock_domain: ClockDomain::MappedCrossClock,
        ..record
    })
}
