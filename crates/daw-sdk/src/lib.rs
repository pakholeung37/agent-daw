//! Snapshot publication and linear history shared by all transports.
use anyhow::{Context, Result, ensure};
use daw_contract::Project;
use std::sync::Arc;

#[derive(Default)]
pub struct Session {
    revision: u64,
    current: Arc<Project>,
    undo: Vec<Arc<Project>>,
    redo: Vec<Arc<Project>>,
}

impl Session {
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn snapshot(&self) -> Arc<Project> {
        self.current.clone()
    }
    pub fn check(&self, base: u64) -> Result<()> {
        ensure!(
            base == self.revision,
            "stale revision {base}, current revision is {}",
            self.revision
        );
        Ok(())
    }
    pub fn commit(&mut self, base: u64, draft: Project) -> Result<()> {
        self.check(base)?;
        daw_core::validate(&draft)?;
        if *self.current != draft {
            self.undo
                .push(std::mem::replace(&mut self.current, Arc::new(draft)));
            self.redo.clear();
            self.revision += 1;
        }
        Ok(())
    }
    pub fn undo(&mut self, base: u64) -> Result<()> {
        self.check(base)?;
        let next = self.undo.pop().context("nothing to undo")?;
        self.redo.push(std::mem::replace(&mut self.current, next));
        self.revision += 1;
        Ok(())
    }
    pub fn redo(&mut self, base: u64) -> Result<()> {
        self.check(base)?;
        let next = self.redo.pop().context("nothing to redo")?;
        self.undo.push(std::mem::replace(&mut self.current, next));
        self.revision += 1;
        Ok(())
    }
}
