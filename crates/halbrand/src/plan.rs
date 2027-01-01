//! Splits the trials, and says what the design of a study cannot show.

use halbrand_bundle::{Contents, Update};
use halbrand_westfold::{plan_until, Plan, PlanReport};

use crate::error::Result;
use crate::stop::StopSignal;
use crate::study::{as_json, Study};
use crate::tables;

impl Study {
    /// Splits the trials by task and outsider agent, and says what the design cannot show.
    ///
    /// Trials that were added since the last plan join the part of their task. This is also the
    /// step that accepts changes to `study.toml`.
    pub fn plan(&self) -> Result<PlanReport> {
        self.stop.check()?;
        let mut contents = self.bundle.load_newest()?;
        let plan = before_a_step(&mut contents, &self.stop)?;
        self.bundle
            .store(&mut contents, |update| store(update, &plan))?;
        Ok(plan.report)
    }
}

/// Plans before a step that needs the splits. Afterwards `contents` holds them. The step stores
/// the plan together with its own result.
pub(crate) fn before_a_step(contents: &mut Contents, stop: &StopSignal) -> Result<Plan> {
    let plan = tables::with_design(contents, |tables| plan_until(tables, stop.flag()))?;
    contents.tables.splits.clone_from(&plan.splits.rows);
    Ok(plan)
}

/// Stores a plan, and its splits if they are new.
pub(crate) fn store(update: &mut Update, plan: &Plan) -> halbrand_bundle::Result<()> {
    let splits = &plan.splits;
    if splits.changed {
        let made_with = splits.made_with.as_ref().map(as_json);
        update.splits(splits.rows.clone(), made_with)?;
    }
    let trials = plan.groups.keys().cloned().collect();
    update.report("plan.json", &plan.report, &trials)
}
