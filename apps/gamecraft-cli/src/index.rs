//! The project index of the CLI's host: `gamecraft-index` (Turso) behind the automation's
//! [`Indexer`] trait. The index lives in the project's folder and is kept from one open to
//! the next while its rows are what the project's files load as.

use gamecraft_automation::{Indexer, ProjectIndex};
use gamecraft_index::Index;
use gamecraft_project::Project;
use gamecraft_world::World;
use serde_json::{Value, json};
use std::path::Path;

/// Opens a Turso index for each project the host opens.
pub struct TursoIndexer;

impl Indexer for TursoIndexer {
    fn open(&mut self, project_dir: Option<&Path>) -> Result<Box<dyn ProjectIndex>, String> {
        Ok(Box::new(TursoIndex(Index::open(project_dir)?)))
    }
}

/// One project's index.
struct TursoIndex(Index);

impl ProjectIndex for TursoIndex {
    fn rebuild(
        &mut self,
        world: &World,
        project: &Project,
        content: Option<u64>,
    ) -> Result<Value, String> {
        let done = match content {
            Some(content) => {
                self.0
                    .rebuild_for(world, Some(project), &gamecraft_index::key(content))
            }
            None => self.0.rebuild(world, Some(project)),
        }?;
        Ok(json!({
            "entities": done.entities,
            "prefabs": done.prefabs,
            "written": done.written,
            "removed": done.removed,
            "anew": done.anew,
        }))
    }

    fn query(&mut self, sql: &str, max_rows: usize) -> Result<Value, String> {
        let answer = self.0.query(sql, max_rows)?;
        Ok(json!({
            "columns": answer.columns,
            "rows": answer.rows,
            "truncated": answer.truncated,
        }))
    }

    fn location(&self) -> Option<String> {
        self.0.path().map(|p| p.display().to_string())
    }

    fn is_current(&mut self, content: u64) -> Result<bool, String> {
        self.0.is_current(&gamecraft_index::key(content))
    }

    fn take_warning(&mut self) -> Option<String> {
        self.0.take_warning()
    }
}
