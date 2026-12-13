//! Run with an untracked .bim.json snapshot, two level IDs and a copy count.
use bimbo_engine::design::{analyze, DesignQuery};
use bimbo_schema::{validate_model, BimboModel};
use serde_json::{json, Value};
use std::{collections::BTreeMap, error::Error, fs, time::Instant};

fn remap(v: &mut Value, ids: &BTreeMap<&str, String>) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|v| remap(v, ids)),
        Value::Object(o) => o.values_mut().for_each(|v| remap(v, ids)),
        Value::String(s) => {
            if let Some(new) = ids.get(s.as_str()) {
                *s = new.clone()
            }
        }
        _ => {}
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [path, from, to, copies] = args.as_slice() else {
        return Err("usage: design_bench FILE FROM TO COPIES".into());
    };
    let mut model: BimboModel = serde_json::from_slice(&fs::read(path)?)?;
    let original = model.clone();
    for i in 1..copies.parse::<usize>()? {
        let ids: BTreeMap<_, _> = original
            .entities
            .keys()
            .filter(|k| !original.roots.contains(k))
            .map(|k| (k.as_str(), format!("copy{i}-{k}")))
            .collect();
        for (old, new) in &ids {
            let mut v = json!(original.entities[*old]);
            remap(&mut v, &ids);
            if v["type"] == "Building" {
                let x = v["placement"]["position"][0].as_f64().unwrap_or_default();
                v["placement"]["position"][0] = json!(x + i as f64 * 200.);
            }
            model
                .entities
                .insert(new.clone(), serde_json::from_value(v)?);
        }
    }
    let start = Instant::now();
    if let Err(e) = validate_model(&model) {
        return Err(format!("{} errors: {:?}", e.len(), e.first()).into());
    }
    println!(
        "{} entities, validate {:.1}ms",
        model.entities.len(),
        start.elapsed().as_secs_f64() * 1000.
    );
    for query in [
        json!({"action":"compare","from":from,"to":to,"layer":"openings","toleranceMm":5}),
        json!({"action":"compare","from":from,"to":to,"layer":"openings","toleranceMm":25}),
        json!({"action":"rank","from":from,"layer":"openings"}),
        json!({"action":"vertical"}),
        json!({"action":"schedules"}),
        json!({"action":"impact","entity":from}),
    ] {
        let q: DesignQuery = serde_json::from_value(query.clone())?;
        let start = Instant::now();
        let data = analyze(None, &model, &q)?;
        let bytes = serde_json::to_vec(&data)?.len();
        println!(
            "{} {:.1}ms {} bytes",
            query,
            start.elapsed().as_secs_f64() * 1000.,
            bytes
        );
        if let Some(pairs) = data["pairs"].as_array() {
            println!(
                "{} same / {}",
                pairs.iter().filter(|p| p["status"] == "same").count(),
                pairs.len()
            );
            for p in pairs.iter().filter(|p| p["status"] != "same").take(2) {
                println!("{p}")
            }
        }
    }
    Ok(())
}
