use crate::manifest::{Manifest, ModKind, SideSpec};
use mod_protocol::identifier::isValidModId;
use mod_protocol::{API_MAJOR, API_MINOR};
use semver::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};

pub const LOADER_DEPENDENCY: &str = "loader";
const RESERVED_IDS: [&str; 3] = ["minecraft", "loader", "c"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem
{
    pub m_mod: String,
    pub m_file: String,
    pub m_reason: String,
}

pub struct Candidate
{
    pub m_manifest: Manifest,
    pub m_file: String,
}

pub struct Resolution
{
    // indices into the candidate list in load order
    pub m_order: Vec<usize>,
    pub m_skipped: Vec<(String, String)>,
    pub m_problems: Vec<Problem>,
    // each mod and the optional dependency it loads without because the installed version is out of range
    pub m_unmatched: Vec<(String, String)>,
}

pub fn parseApi(api: &str) -> Option<(u32, u32)>
{
    let (major, minor) = api.split_once('.').unwrap_or((api, "0"));
    Some((major.parse().ok()?, minor.trim_end_matches(".x").parse().ok()?))
}

fn versionReq(text: &str) -> Result<VersionReq, String>
{
    let normalized: &str = if text.trim() == "*" { "*" } else { text };
    VersionReq::parse(normalized).map_err(|error| format!("bad version range '{text}': {error}"))
}

struct Resolver<'a>
{
    m_candidates: &'a [Candidate],
    m_physical: SideSpec,
    m_problems: Vec<Problem>,
    // valid mods that run only on the other side, a dependency on one is met but adds no order
    m_otherSide: BTreeSet<usize>,
    m_unmatched: BTreeSet<(usize, String)>,
}

// one load order rule, a depends entry is hard and every hint or optional entry is soft
struct Edge
{
    m_from: usize,
    m_to: usize,
    m_hard: bool,
    // the mod whose manifest asks for the rule and the mod it names
    m_owner: usize,
    m_other: usize,
}

impl Resolver<'_>
{
    fn problem(&mut self, index: usize, reason: String)
    {
        let candidate: &Candidate = &self.m_candidates[index];

        self.m_problems.push(Problem {
            m_mod: candidate.m_manifest.id.clone(),
            m_file: candidate.m_file.clone(),
            m_reason: reason,
        });
    }

    fn validate(&mut self, index: usize) -> bool
    {
        let manifest: &Manifest = &self.m_candidates[index].m_manifest;
        let mut reasons: Vec<String> = Vec::new();

        if !isValidModId(&manifest.id)
        {
            reasons.push(format!("mod id '{}' must match [a-z0-9_]{{2,64}}", manifest.id));
        }

        if RESERVED_IDS.contains(&manifest.id.as_str())
        {
            reasons.push(format!("mod id '{}' is reserved", manifest.id));
        }

        if let Err(error) = Version::parse(&manifest.version)
        {
            reasons.push(format!("version '{}' is not semver: {error}", manifest.version));
        }

        match parseApi(&manifest.api)
        {
            Some((major, minor)) if major == API_MAJOR && API_MINOR.checked_sub(minor).is_some() =>
            {}
            Some((major, _)) if major < API_MAJOR => reasons.push(format!(
                "was built for loader API {}, this loader has {API_MAJOR}.{API_MINOR}: rebuild the mod with SDK {API_MAJOR}",
                manifest.api
            )),

            Some(_) =>
            {
                reasons.push(format!("needs loader API {} but this loader has {API_MAJOR}.{API_MINOR}", manifest.api))
            }

            None => reasons.push(format!("api '{}' is not major.minor", manifest.api)),
        }

        let failed: bool = !reasons.is_empty();

        for reason in reasons
        {
            self.problem(index, reason);
        }

        !failed
    }

    fn matchesSide(&self, index: usize) -> bool
    {
        let side: SideSpec = self.m_candidates[index].m_manifest.side;
        side == SideSpec::Both || side == self.m_physical
    }
}

// one id may come from two files only when a mod owns it and another provides it, then the higher version wins
// two providers with no owner are rival implementations, both are refused so the player picks one
fn pickDuplicates(resolver: &mut Resolver<'_>, active: &mut BTreeSet<usize>)
{
    let mut owners: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    for index in active.iter().copied()
    {
        let manifest: &Manifest = &resolver.m_candidates[index].m_manifest;
        // a mod that lists a name twice or provides its own id is still one owner of it
        let names: BTreeSet<&String> = std::iter::once(&manifest.id).chain(&manifest.provides).collect();

        for name in names
        {
            owners.entry(name.clone()).or_default().push(index);
        }
    }

    for (id, indices) in owners
    {
        // an earlier group may already have refused some of these files
        let indices: Vec<usize> = indices.into_iter().filter(|index| active.contains(index)).collect();
        if indices.len() < 2
        {
            continue;
        }

        let owned: bool = indices.iter().any(|index| resolver.m_candidates[*index].m_manifest.id == id);
        let provided: bool =
            indices.iter().any(|index| resolver.m_candidates[*index].m_manifest.provides.contains(&id));
        let files: Vec<String> = indices.iter().map(|index| resolver.m_candidates[*index].m_file.clone()).collect();

        if owned && provided
        {
            let best: usize = *indices
                .iter()
                .max_by_key(|index| Version::parse(&resolver.m_candidates[**index].m_manifest.version).ok())
                .expect("a duplicate set has members");

            for index in indices.iter().copied().filter(|index| *index != best)
            {
                resolver.problem(
                    index,
                    format!("'{id}' also comes from {}, which wins by version", resolver.m_candidates[best].m_file),
                );
                active.remove(&index);
            }

            continue;
        }

        let reason: String = match owned
        {
            true => format!("mod id '{id}' is used by several files: {}", files.join(", ")),
            false => format!("'{id}' is provided by several mods, keep one of: {}", files.join(", ")),
        };

        for index in indices
        {
            resolver.problem(index, reason.clone());
            active.remove(&index);
        }
    }
}

fn findProvider(candidates: &[Candidate], active: &BTreeSet<usize>, id: &str) -> Option<usize>
{
    active.iter().copied().find(|index| {
        let manifest: &Manifest = &candidates[*index].m_manifest;
        manifest.id == id || manifest.provides.iter().any(|alias| alias == id)
    })
}

fn checkRelations(resolver: &mut Resolver<'_>, active: &BTreeSet<usize>) -> BTreeSet<usize>
{
    let loader: Version = Version::parse(crate::LOADER_VERSION).expect("the crate version is semver");
    let mut failed: BTreeSet<usize> = BTreeSet::new();

    for index in active.iter().copied()
    {
        let manifest: Manifest = resolver.m_candidates[index].m_manifest.clone();
        for (dependency, range) in &manifest.depends
        {
            let requirement: VersionReq = match versionReq(range)
            {
                Ok(requirement) => requirement,

                Err(reason) =>
                {
                    resolver.problem(index, reason);
                    failed.insert(index);
                    continue;
                }
            };

            if dependency == LOADER_DEPENDENCY
            {
                if !requirement.matches(&loader)
                {
                    resolver.problem(index, format!("needs loader {range}, this is {loader}"));
                    failed.insert(index);
                }

                continue;
            }

            match findProvider(resolver.m_candidates, active, dependency)
            {
                Some(provider) =>
                {
                    let version: Option<Version> =
                        Version::parse(&resolver.m_candidates[provider].m_manifest.version).ok();

                    if !version.as_ref().is_some_and(|version| requirement.matches(version))
                    {
                        let found: String = resolver.m_candidates[provider].m_manifest.version.clone();
                        resolver.problem(index, format!("needs {dependency} {range}, found {found}"));
                        failed.insert(index);
                    }
                }

                None => match findProvider(resolver.m_candidates, &resolver.m_otherSide, dependency)
                {
                    Some(provider) if !matches(resolver.m_candidates, provider, &requirement) =>
                    {
                        let found: String = resolver.m_candidates[provider].m_manifest.version.clone();
                        resolver.problem(index, format!("needs {dependency} {range}, found {found}"));
                        failed.insert(index);
                    }

                    Some(_) =>
                    {}

                    None =>
                    {
                        resolver.problem(index, format!("needs {dependency} {range}, which is not installed"));
                        failed.insert(index);
                    }
                },
            }
        }

        for (dependency, range) in &manifest.optional
        {
            checkOptional(resolver, active, index, dependency, range);
        }

        for (broken, range) in &manifest.breaks
        {
            let requirement: VersionReq = match versionReq(range)
            {
                Ok(requirement) => requirement,

                Err(reason) =>
                {
                    resolver.problem(index, reason);
                    failed.insert(index);
                    continue;
                }
            };

            if let Some(other) = findProvider(resolver.m_candidates, active, broken)
                && other != index
                && Version::parse(&resolver.m_candidates[other].m_manifest.version)
                    .is_ok_and(|version| requirement.matches(&version))
            {
                resolver.problem(index, format!("is incompatible with {broken} {range}, remove one of them"));
                failed.insert(index);
            }
        }
    }

    failed
}

fn matches(candidates: &[Candidate], provider: usize, requirement: &VersionReq) -> bool
{
    Version::parse(&candidates[provider].m_manifest.version).is_ok_and(|version| requirement.matches(&version))
}

// an optional dependency out of range is left out, the mod loads without it and orders as if it were absent
fn checkOptional(resolver: &mut Resolver<'_>, active: &BTreeSet<usize>, index: usize, dependency: &str, range: &str)
{
    let Some(provider) = findProvider(resolver.m_candidates, active, dependency)
    else
    {
        return;
    };

    let reason: Option<String> = match versionReq(range)
    {
        Ok(requirement) if matches(resolver.m_candidates, provider, &requirement) => None,

        Ok(_) =>
        {
            let found: &str = &resolver.m_candidates[provider].m_manifest.version;
            Some(format!("works with {dependency} {range}, found {found}, loading without it"))
        }

        Err(reason) => Some(format!("{reason}, loading without {dependency}")),
    };

    let Some(reason) = reason
    else
    {
        return;
    };

    resolver.problem(index, reason);
    resolver.m_unmatched.insert((index, dependency.to_owned()));
}

// a mod whose dependency failed fails too, so the report names the root cause and every casualty
fn cascade(resolver: &mut Resolver<'_>, active: &mut BTreeSet<usize>, mut failed: BTreeSet<usize>)
{
    while !failed.is_empty()
    {
        for index in &failed
        {
            active.remove(index);
        }

        let mut next: BTreeSet<usize> = BTreeSet::new();

        for index in active.iter().copied()
        {
            let manifest: Manifest = resolver.m_candidates[index].m_manifest.clone();
            for dependency in manifest.depends.keys().filter(|dependency| *dependency != LOADER_DEPENDENCY)
            {
                if findProvider(resolver.m_candidates, active, dependency).is_none()
                    && failed.iter().any(|gone| {
                        let goneManifest: &Manifest = &resolver.m_candidates[*gone].m_manifest;
                        goneManifest.id == *dependency || goneManifest.provides.contains(dependency)
                    })
                {
                    resolver.problem(index, format!("needs {dependency}, which failed to load"));
                    next.insert(index);
                }
            }
        }

        failed = next;
    }
}

// every installed file counts so a mod skipped for its side or failed still keeps its library
fn needed(candidates: &[Candidate], library: usize) -> bool
{
    let manifest: &Manifest = &candidates[library].m_manifest;
    let names = |id: &String| *id == manifest.id || manifest.provides.contains(id);

    candidates
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != library)
        .any(|(_, user)| user.m_manifest.depends.keys().chain(user.m_manifest.optional.keys()).any(names))
}

// an unused library still loads but the player learns it can go
fn checkLibraries(resolver: &mut Resolver<'_>, active: &BTreeSet<usize>)
{
    for index in active.iter().copied()
    {
        let library: bool = resolver.m_candidates[index].m_manifest.kind == ModKind::Library;
        if !library || needed(resolver.m_candidates, index)
        {
            continue;
        }

        resolver.problem(index, "is a library that no installed mod uses".to_owned());
    }
}

fn edges(resolver: &Resolver<'_>, active: &BTreeSet<usize>) -> Vec<Edge>
{
    let mut edges: Vec<Edge> = Vec::new();

    for index in active.iter().copied()
    {
        let manifest: &Manifest = &resolver.m_candidates[index].m_manifest;
        let optional =
            manifest.optional.keys().filter(|other| !resolver.m_unmatched.contains(&(index, (*other).clone())));
        let befores = manifest
            .depends
            .keys()
            .map(|other| (other, true))
            .chain(optional.chain(manifest.load.after.iter()).map(|other| (other, false)));

        for (other, hard) in befores
        {
            if let Some(provider) = findProvider(resolver.m_candidates, active, other)
            {
                edges.push(Edge { m_from: provider, m_to: index, m_hard: hard, m_owner: index, m_other: provider });
            }
        }

        for other in &manifest.load.before
        {
            if let Some(provider) = findProvider(resolver.m_candidates, active, other)
            {
                edges.push(Edge { m_from: index, m_to: provider, m_hard: false, m_owner: index, m_other: provider });
            }
        }
    }

    edges
}

// mods in id order whenever several are free to load, the mods a cycle holds back are left out
fn order(resolver: &Resolver<'_>, active: &BTreeSet<usize>, edges: &[&Edge]) -> Vec<usize>
{
    let mut next: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut incoming: BTreeMap<usize, usize> = active.iter().map(|index| (*index, 0)).collect();

    for edge in edges.iter().filter(|edge| edge.m_from != edge.m_to)
    {
        if next.entry(edge.m_from).or_default().insert(edge.m_to)
        {
            *incoming.get_mut(&edge.m_to).expect("both ends are active") += 1;
        }
    }

    let idOf = |index: usize| resolver.m_candidates[index].m_manifest.id.clone();
    let mut ready: BTreeSet<(String, usize)> =
        incoming.iter().filter(|(_, count)| **count == 0).map(|(index, _)| (idOf(*index), *index)).collect();
    let mut order: Vec<usize> = Vec::new();

    while let Some(first) = ready.pop_first()
    {
        order.push(first.1);

        for target in next.get(&first.1).cloned().unwrap_or_default()
        {
            let count: &mut usize = incoming.get_mut(&target).expect("edge targets are active");
            *count -= 1;
            if *count == 0
            {
                ready.insert((idOf(target), target));
            }
        }
    }

    order
}

fn reaches(edges: &[&Edge], from: usize, target: usize) -> bool
{
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut stack: Vec<usize> = vec![from];

    while let Some(node) = stack.pop()
    {
        for edge in edges.iter().filter(|edge| edge.m_from == node)
        {
            if edge.m_to == target
            {
                return true;
            }

            if seen.insert(edge.m_to)
            {
                stack.push(edge.m_to);
            }
        }
    }

    false
}

// soft hints inside a cycle give way first, only depends entries that loop disable mods
fn sort(resolver: &mut Resolver<'_>, active: &BTreeSet<usize>) -> Vec<usize>
{
    let all: Vec<Edge> = edges(resolver, active);
    let first: Vec<usize> = order(resolver, active, &all.iter().collect::<Vec<&Edge>>());
    let blocked: BTreeSet<usize> = active.iter().copied().filter(|index| !first.contains(index)).collect();
    if blocked.is_empty()
    {
        return first;
    }

    let closing = |edge: &&Edge| !edge.m_hard && blocked.contains(&edge.m_from) && blocked.contains(&edge.m_to);
    let idOf = |index: usize| resolver.m_candidates[index].m_manifest.id.clone();

    for edge in all.iter().filter(closing)
    {
        let other: String = idOf(edge.m_other);
        resolver.problem(edge.m_owner, format!("load order hint for {other} ignored, it closes a cycle"));
    }

    let kept: Vec<&Edge> = all.iter().filter(|edge| !closing(edge)).collect();
    let order: Vec<usize> = order(resolver, active, &kept);
    let left: Vec<usize> = active.iter().copied().filter(|index| !order.contains(index)).collect();
    let inner: Vec<&Edge> =
        kept.iter().copied().filter(|edge| left.contains(&edge.m_from) && left.contains(&edge.m_to)).collect();
    let cycle: Vec<usize> = left.iter().copied().filter(|index| reaches(&inner, *index, *index)).collect();
    let names: Vec<String> = cycle.iter().map(|index| idOf(*index)).collect();

    for index in left.iter().copied()
    {
        let reason: String = if cycle.contains(&index)
        {
            format!("load order cycle between {}", names.join(", "))
        }
        else
        {
            let blocker: usize = inner.iter().find(|edge| edge.m_to == index).map_or(index, |edge| edge.m_from);
            format!("needs {}, which is in a load order cycle", idOf(blocker))
        };

        resolver.problem(index, reason);
    }

    order
}

pub fn resolve(candidates: &[Candidate], physical: SideSpec) -> Resolution
{
    let mut resolver: Resolver<'_> = Resolver {
        m_candidates: candidates,
        m_physical: physical,
        m_problems: Vec::new(),
        m_otherSide: BTreeSet::new(),
        m_unmatched: BTreeSet::new(),
    };
    let mut skipped: Vec<(String, String)> = Vec::new();
    let mut active: BTreeSet<usize> = BTreeSet::new();

    for index in 0..candidates.len()
    {
        if !resolver.validate(index)
        {
            continue;
        }

        if !resolver.matchesSide(index)
        {
            skipped.push((
                candidates[index].m_manifest.id.clone(),
                format!("{:?} only", candidates[index].m_manifest.side),
            ));
            resolver.m_otherSide.insert(index);
            continue;
        }

        active.insert(index);
    }

    pickDuplicates(&mut resolver, &mut active);

    let failed: BTreeSet<usize> = checkRelations(&mut resolver, &active);
    cascade(&mut resolver, &mut active, failed);
    checkLibraries(&mut resolver, &active);

    let order: Vec<usize> = sort(&mut resolver, &active);
    let unmatched: Vec<(String, String)> = resolver
        .m_unmatched
        .iter()
        .map(|(index, dependency)| (candidates[*index].m_manifest.id.clone(), dependency.clone()))
        .collect();
    Resolution { m_order: order, m_skipped: skipped, m_problems: resolver.m_problems, m_unmatched: unmatched }
}
