//! Dependency resolution of packages and workloads.

use std::collections::BTreeSet;

use crate::error::{Error, Result};
use crate::feed::{Feed, Package, host_triple};

/// The package ids a request names: the members of each workload and each single package, in the order given,
/// without repeats.
pub fn roots(feed: &Feed, workloads: &[String], packages: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for w in workloads {
        let workload = feed.workload(w).ok_or_else(|| Error::UnknownWorkload(w.clone()))?;
        for p in &workload.packages {
            if !out.contains(p) {
                out.push(p.clone());
            }
        }
    }
    for p in packages {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    for p in &out {
        feed.package(p).ok_or_else(|| Error::UnknownPackage(p.clone()))?;
    }
    Ok(out)
}

/// The packages of `roots` and everything they depend on, dependencies first. A package without a build for
/// this platform is an error, with the package named.
pub fn resolve<'a>(feed: &'a Feed, roots: &[String]) -> Result<Vec<&'a Package>> {
    let mut order: Vec<&Package> = Vec::new();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&str> = Vec::new();
    for r in roots {
        visit(feed, r, &mut order, &mut done, &mut stack, None)?;
    }
    Ok(order)
}

fn visit<'a>(
    feed: &'a Feed,
    id: &str,
    order: &mut Vec<&'a Package>,
    done: &mut BTreeSet<&'a str>,
    stack: &mut Vec<&'a str>,
    needed_by: Option<&str>,
) -> Result<()> {
    let pkg = match feed.package(id) {
        Some(p) => p,
        None => {
            return Err(match needed_by {
                Some(by) => Error::MissingDependency { package: by.to_string(), dependency: id.to_string() },
                None => Error::UnknownPackage(id.to_string()),
            });
        }
    };
    if done.contains(pkg.id.as_str()) {
        return Ok(());
    }
    if stack.contains(&pkg.id.as_str()) {
        return Err(Error::DependencyCycle(pkg.id.clone()));
    }
    if !pkg.targets.contains_key(host_triple()) {
        return Err(Error::NoTarget { id: pkg.id.clone(), triple: host_triple().to_string() });
    }
    stack.push(&pkg.id);
    for d in &pkg.depends {
        visit(feed, d, order, done, stack, Some(&pkg.id))?;
    }
    stack.pop();
    done.insert(&pkg.id);
    order.push(pkg);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{FeedSpec, PackageSpec};

    fn feed(specs: Vec<PackageSpec>, workloads: &[(&str, &[&str])]) -> Feed {
        let mut spec = FeedSpec::new("stable");
        spec.packages = specs;
        spec.workloads =
            workloads.iter().map(|(i, p)| (i.to_string(), p.iter().map(|s| s.to_string()).collect())).collect();
        serde_json::from_slice(&spec.to_json()).unwrap()
    }

    fn ids(v: &[&Package]) -> Vec<String> {
        v.iter().map(|p| p.id.clone()).collect()
    }

    #[test]
    fn dependencies_come_first() {
        let f = feed(
            vec![
                PackageSpec::new("agent", "1.0.0").depends(&["runtime"]),
                PackageSpec::new("runtime", "1.0.0"),
                PackageSpec::new("lone", "1.0.0"),
            ],
            &[("w", &["agent", "lone"])],
        );
        let r = roots(&f, &["w".into()], &[]).unwrap();
        assert_eq!(ids(&resolve(&f, &r).unwrap()), ["runtime", "agent", "lone"]);
    }

    #[test]
    fn a_shared_dependency_appears_once() {
        let f = feed(
            vec![
                PackageSpec::new("a", "1.0.0").depends(&["rt"]),
                PackageSpec::new("b", "1.0.0").depends(&["rt"]),
                PackageSpec::new("rt", "1.0.0"),
            ],
            &[],
        );
        let r = roots(&f, &[], &["a".into(), "b".into()]).unwrap();
        assert_eq!(ids(&resolve(&f, &r).unwrap()), ["rt", "a", "b"]);
    }

    #[test]
    fn a_cycle_is_reported() {
        let f = feed(
            vec![PackageSpec::new("a", "1.0.0").depends(&["b"]), PackageSpec::new("b", "1.0.0").depends(&["a"])],
            &[],
        );
        assert!(matches!(resolve(&f, &["a".into()]), Err(Error::DependencyCycle(_))));
    }

    #[test]
    fn a_missing_dependency_names_both() {
        let f = feed(vec![PackageSpec::new("a", "1.0.0").depends(&["ghost"])], &[]);
        match resolve(&f, &["a".into()]) {
            Err(Error::MissingDependency { package, dependency }) => {
                assert_eq!((package.as_str(), dependency.as_str()), ("a", "ghost"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_names_are_errors() {
        let f = feed(vec![PackageSpec::new("a", "1.0.0")], &[]);
        assert!(matches!(roots(&f, &["nope".into()], &[]), Err(Error::UnknownWorkload(_))));
        assert!(matches!(roots(&f, &[], &["nope".into()]), Err(Error::UnknownPackage(_))));
    }

    #[test]
    fn a_package_without_a_build_for_this_platform_is_refused() {
        let f = feed(vec![PackageSpec::new("a", "1.0.0").only_target("riscv64-unknown-none")], &[]);
        assert!(matches!(resolve(&f, &["a".into()]), Err(Error::NoTarget { .. })));
    }
}
