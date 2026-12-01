//! `todo task feature_schema [feature:Name]` prints contracts as JSON;
//! `todo task inspect_feature [feature:Name]` prints the same data as text.

use async_trait::async_trait;
use loco_rs::app::AppContext;
use loco_rs::task::{Task, TaskInfo, Vars};
use serde_json::Value;

use crate::features::api;

fn schemas(vars: &Vars) -> loco_rs::Result<Vec<Value>> {
    match vars.cli_arg("feature") {
        Ok(name) => api()
            .schema(name)
            .map(|s| vec![s])
            .map_err(|e| loco_rs::Error::Message(e.to_string())),
        Err(_) => Ok(api().schemas()),
    }
}

pub struct FeatureSchema;

#[async_trait]
impl Task for FeatureSchema {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "feature_schema".into(),
            detail: "Print feature contracts as JSON".into(),
        }
    }

    async fn run(&self, _ctx: &AppContext, vars: &Vars) -> loco_rs::Result<()> {
        let schemas = schemas(vars)?;
        let value = if vars.cli_arg("feature").is_ok() {
            schemas[0].clone()
        } else {
            Value::from(schemas)
        };
        println!("{}", serde_json::to_string_pretty(&value)?);
        Ok(())
    }
}

pub struct InspectFeature;

#[async_trait]
impl Task for InspectFeature {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "inspect_feature".into(),
            detail: "Print feature contracts as text".into(),
        }
    }

    async fn run(&self, _ctx: &AppContext, vars: &Vars) -> loco_rs::Result<()> {
        for schema in schemas(vars)? {
            println!("{}", heim::schema::inspect(&schema));
        }
        Ok(())
    }
}
