//! Inspect the parts, mount order and weighted groups used for live vehicles.
use crate::print_ids;
use anyhow::{Context, Result};
use crt_core::vehicles::VehicleCatalog;
use serde_json::json;

pub enum Query {
    Models(Option<String>),
    Parts(Option<String>),
    Groups(Option<String>),
}

impl Query {
    pub fn run(self, data: &VehicleCatalog) -> Result<()> {
        match self {
            Self::Models(None) => print_ids(data.prototypes().keys().map(String::as_str))?,
            Self::Parts(None) => print_ids(data.parts().keys().map(String::as_str))?,
            Self::Groups(None) => print_ids(data.groups().keys().map(String::as_str))?,
            Self::Models(Some(id)) => {
                let prototype = data
                    .prototypes()
                    .get(&id)
                    .with_context(|| format!("unknown vehicle {id}"))?;
                let mut model = json!(prototype);
                model["id"] = id.into();
                println!("{model}");
            }
            Self::Parts(Some(id)) => {
                let part = data
                    .parts()
                    .get(&id)
                    .with_context(|| format!("unknown vehicle part {id}"))?;
                let mut definition = json!(part);
                definition["id"] = id.into();
                println!("{definition}");
            }
            Self::Groups(Some(id)) => {
                let members = data
                    .groups()
                    .get(&id)
                    .with_context(|| format!("unknown vehicle group {id}"))?;
                let group = json!({"id":id,"members":members.iter().map(|(model,weight)| json!({"vehicle":model,"weight":weight})).collect::<Vec<_>>()});
                println!("{group}");
            }
        }
        Ok(())
    }
}
