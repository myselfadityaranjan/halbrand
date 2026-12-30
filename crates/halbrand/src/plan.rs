//! Splits the trials, and says what the design of a study cannot show.

use halbrand_bundle::{Contents, Update};
use halbrand_westfold::{plan, Plan, PlanReport};

use crate::error::Result;
use crate::study::{as_json, Study};
use crate::tables;

impl Study {
    /// Splits the trials by task and outsider agent, and says what the design cannot show.
    ///
    /// Trials that were added since the last plan join the part of their task. This is also the
    /// step that accepts changes to `study.toml`.
    pub fn plan(&self) -> Result<PlanReport> {
        self.plan_first(&mut self.bundle.load_newest()?)
    }

    /// Plans before a step that needs the splits. Afterwards `contents` holds them.
    pub(crate) fn plan_first(&self, contents: &mut Contents) -> Result<PlanReport> {
        let plan = plan(&tables::of_design(contents)?)?;
        self.stop.check()?;
        self.bundle.store(contents, |update| store(update, &plan))?;
        Ok(plan.report)
    }

    /// Like [`plan_first`](Self::plan_first), but goes on if the study cannot be changed.
    pub(crate) fn plan_if_possible(&self, contents: &mut Contents) -> Result<PlanReport> {
        let plan = plan(&tables::of_design(contents)?)?;
        self.store_if_possible(contents, |update| store(update, &plan))?;
        contents.tables.splits = plan.splits.rows;
        Ok(plan.report)
    }
}

/// Stores a plan, and its splits if they are new.
pub(crate) fn store(update: &mut Update, plan: &Plan) -> halbrand_bundle::Result<()> {
    let splits = &plan.splits;
    if splits.changed {
        let made_with = splits.made_with.as_ref().map(as_json);
        update.splits(splits.rows.clone(), made_with)?;
    }
    let trials = plan.trials.iter().cloned().collect();
    update.report("plan.json", &plan.report, &trials)
}
