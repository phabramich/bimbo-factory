use std::collections::BTreeMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entities::{Entity, EntityId, EntityMeta, SiteEntity};
use crate::{BIMBO_FORMAT, BIMBO_VERSION};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BimboModel {
    pub format: String,
    pub version: String,
    pub revision: u64,
    pub roots: Vec<EntityId>,
    pub entities: BTreeMap<EntityId, Arc<Entity>>,
}

impl BimboModel {
    pub fn empty_site(site_id: impl Into<String>, site_name: impl Into<String>) -> Self {
        let id = site_id.into();
        let site = SiteEntity {
            id: id.clone(),
            name: site_name.into(),
            parent: None,
            meta: EntityMeta::default(),
            world: None,
            boundary: None,
        };
        let mut entities = BTreeMap::new();
        entities.insert(id.clone(), Arc::new(Entity::Site(site)));
        Self {
            format: BIMBO_FORMAT.to_owned(),
            version: BIMBO_VERSION.to_owned(),
            revision: 0,
            roots: vec![id],
            entities,
        }
    }

    pub fn root_site(&self) -> Option<&SiteEntity> {
        let root_id = self.roots.first()?;
        match self.entities.get(root_id)?.as_ref() {
            Entity::Site(site) => Some(site),
            _ => None,
        }
    }
}
