use super::super::profile::Profile;
use super::parser;
use super::{
    BoundField, Query, Reduction, Row, WaveError, aggregate::Accumulator, eval::Evaluator, event,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub(crate) struct Plan {
    pub(crate) queries: Vec<Query>,
    pub(crate) refs: Vec<(Option<String>, String)>,
    pub(crate) unused: Vec<(Option<String>, String)>,
    roots: Vec<Root>,
}

struct Root {
    source: usize,
    steps: Vec<Step>,
    outputs: Vec<(usize, usize)>,
}
struct Step {
    parent: usize,
    query: usize,
    stage: usize,
}

impl Plan {
    pub(in crate::cmd::property) fn compile(
        names: &[String],
        bindings: &event::Bindings,
        profile: &mut Profile,
    ) -> Result<Self, WaveError> {
        let mut queries = names
            .iter()
            .map(|name| {
                let ast = profile.measure("parse", || parser::parse(name))?;
                let expanded = profile.measure("expand", || bindings.expand(&ast, ""))?;
                Query::lower(name, &expanded)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut refs = Vec::new();
        let mut unused = Vec::new();
        for q in &mut queries {
            if matches!(q.reduction, Some(Reduction::Count)) {
                q.collect_refs(&mut unused);
                q.prune();
            }
        }
        let mut roots = Vec::new();
        let mut sources = HashMap::new();
        let mut prefixes = HashMap::new();
        for (query, q) in queries.iter().enumerate() {
            q.collect_refs(&mut refs);
            let id = *sources.entry((&q.event, &q.projection)).or_insert_with(|| {
                roots.push(Root {
                    source: query,
                    steps: vec![],
                    outputs: vec![],
                });
                roots.len() - 1
            });
            let root = &mut roots[id];
            let mut parent = 0;
            for (stage, op) in q.stages.iter().enumerate() {
                parent = *prefixes.entry((id, parent, op)).or_insert_with(|| {
                    root.steps.push(Step {
                        parent,
                        query,
                        stage,
                    });
                    root.steps.len()
                });
            }
            root.outputs.push((query, parent));
        }
        refs.sort_unstable();
        refs.dedup();
        unused.retain(|name| refs.binary_search(name).is_err());
        Ok(Self {
            unused,
            queries,
            refs,
            roots,
        })
    }

    pub(crate) fn execute<'a>(
        &'a self,
        engine: &mut Evaluator<'a>,
        max: Option<usize>,
    ) -> Result<Vec<Value>, WaveError> {
        let mut results = vec![Value::Null; self.queries.len()];
        for root in &self.roots {
            let q = &self.queries[root.source];
            let events = engine.events(&q.event);
            let mut sinks = Vec::new();
            for &(index, slot) in &root.outputs {
                let q = &self.queries[index];
                if slot == 0 && q.group.is_none() && matches!(q.reduction, Some(Reduction::Count)) {
                    let count = events.count();
                    results[index] = json!({"expr":q.name,"count":count,"value":count});
                } else {
                    sinks.push((index, slot, Sink::bind(q, engine)));
                }
            }
            if sinks.is_empty() {
                continue;
            }
            let projection = q.project(engine);
            let mut steps = root
                .steps
                .iter()
                .map(|step| {
                    (
                        step.parent,
                        self.queries[step.query].stages[step.stage].bind(engine),
                    )
                })
                .collect::<Vec<_>>();
            let mut slots = vec![None; steps.len() + 1];
            for (a, b) in events.iter() {
                slots[0] = Some(projection.value(a, b));
                for (index, (parent, op)) in steps.iter_mut().enumerate() {
                    slots[index + 1] = slots[*parent].and_then(|item| op.apply(a, item));
                }
                for (_, slot, sink) in &mut sinks {
                    let Some(item) = slots[*slot] else { continue };
                    match sink {
                        Sink::Rows { count, rows } => {
                            if *count < max.unwrap_or(usize::MAX) {
                                rows.push(projection.row(engine, a, b, item));
                            }
                            *count += 1;
                        }
                        Sink::Total(op, state) => state.push(op, item, engine.time(a).cycle)?,
                        Sink::Grouped(op, key, groups) => groups
                            .entry(key.get(a, b))
                            .or_default()
                            .push(op, item, engine.time(a).cycle)?,
                    }
                }
            }
            for (index, _, sink) in sinks {
                results[index] = sink.finish(&self.queries[index])?;
            }
        }
        Ok(results)
    }
}

enum Sink<'a> {
    Rows {
        count: usize,
        rows: Vec<Row>,
    },
    Total(&'a Reduction, Accumulator),
    Grouped(
        &'a Reduction,
        BoundField<'a>,
        BTreeMap<Option<u64>, Accumulator>,
    ),
}
impl<'a> Sink<'a> {
    fn bind(q: &'a Query, engine: &mut Evaluator<'a>) -> Self {
        match (&q.reduction, &q.group) {
            (None, _) => Self::Rows {
                count: 0,
                rows: vec![],
            },
            (Some(op), None) => Self::Total(op, Accumulator::default()),
            (Some(op), Some(key)) => Self::Grouped(op, key.bind(engine), BTreeMap::new()),
        }
    }
    fn finish(self, q: &Query) -> Result<Value, WaveError> {
        Ok(match self {
            Self::Rows { count, rows } => {
                json!({"expr":q.name,"count":count,"fields":q.labels(),"rows":rows})
            }
            Self::Total(op, state) => {
                let count = state.count;
                json!({"expr":q.name,"count":count,"value":state.finish(op)?})
            }
            Self::Grouped(op, _, groups) => {
                let mut count = 0;
                let mut results = Vec::with_capacity(groups.len());
                for (key, state) in groups {
                    count += state.count;
                    results.push(json!({"key":key,"count":state.count,"value":state.finish(op)?}));
                }
                json!({"expr":q.name,"count":count,"groups":results})
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_only_needs_values_up_to_the_last_filter() {
        let names = [
            "count(scan(sample(req,payload),0,state()+item()))",
            "count(map(filter(sample(req,x),item()>0),item()+y))",
        ]
        .map(String::from);
        let plan = Plan::compile(&names, &Default::default(), &mut Profile::default()).unwrap();
        assert_eq!(plan.refs, [(None, "req".into()), (None, "x".into())]);
        assert_eq!(plan.unused, [(None, "payload".into()), (None, "y".into())]);
        assert!(plan.roots[0].steps.is_empty());
        assert_eq!(plan.roots[1].steps.len(), 1);
    }

    #[test]
    fn sharing_includes_the_parent_and_scan_seed() {
        let inputs = [
            "sum(scan(sample(req,x),0,state()+item()))",
            "max(scan(sample(req,x),0,state()+item()))",
            "count(filter(scan(sample(req,x),0,state()+item()),item()>2))",
            "sum(scan(filter(sample(req,x),item()>2),0,state()+item()))",
            "sum(scan(sample(req,x),1,state()+item()))",
            "sum(scan(sample(rsp,x),0,state()+item()))",
        ]
        .map(String::from);
        let plan = Plan::compile(&inputs, &Default::default(), &mut Profile::default()).unwrap();
        assert_eq!(plan.roots.len(), 2);
        assert_eq!(plan.roots[0].steps.len(), 5);
        assert_eq!(
            plan.roots[0].outputs,
            [(0, 1), (1, 1), (2, 2), (3, 4), (4, 5)]
        );
        assert_eq!(plan.roots[1].outputs, [(5, 1)]);
    }
}
