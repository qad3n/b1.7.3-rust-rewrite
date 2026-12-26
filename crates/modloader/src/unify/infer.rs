use crate::content::tags;
use crate::{log, registry};
use mod_protocol::Identifier;
use mod_protocol::abi::RegistryKind;
use std::collections::{BTreeMap, BTreeSet};

const COMMON: &str = "c";
const UNIFY: &str = "unify";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Affix
{
    Prefix(&'static str),
    Suffix(&'static str),
}

// gated kinds need a known material
struct Rule
{
    m_kind: &'static str,
    m_affix: Affix,
    m_gated: bool,
}

const RULES: [Rule; 16] = [
    Rule { m_kind: "ingots", m_affix: Affix::Suffix("_ingot"), m_gated: false },
    Rule { m_kind: "ingots", m_affix: Affix::Prefix("ingot_"), m_gated: false },
    Rule { m_kind: "nuggets", m_affix: Affix::Suffix("_nugget"), m_gated: false },
    Rule { m_kind: "nuggets", m_affix: Affix::Prefix("nugget_"), m_gated: false },
    Rule { m_kind: "dusts", m_affix: Affix::Suffix("_dust"), m_gated: false },
    Rule { m_kind: "dusts", m_affix: Affix::Prefix("dust_"), m_gated: false },
    Rule { m_kind: "gems", m_affix: Affix::Suffix("_gem"), m_gated: false },
    Rule { m_kind: "gems", m_affix: Affix::Prefix("gem_"), m_gated: false },
    Rule { m_kind: "ores", m_affix: Affix::Suffix("_ore"), m_gated: false },
    Rule { m_kind: "ores", m_affix: Affix::Prefix("ore_"), m_gated: false },
    Rule { m_kind: "gears", m_affix: Affix::Suffix("_gear"), m_gated: false },
    Rule { m_kind: "plates", m_affix: Affix::Suffix("_plate"), m_gated: true },
    Rule { m_kind: "rods", m_affix: Affix::Suffix("_rod"), m_gated: true },
    Rule { m_kind: "storage_blocks", m_affix: Affix::Suffix("_block"), m_gated: true },
    Rule { m_kind: "storage_blocks", m_affix: Affix::Prefix("block_"), m_gated: true },
    Rule { m_kind: "raw_materials", m_affix: Affix::Prefix("raw_"), m_gated: true },
];

const VANILLA: [(&str, &str); 2] = [("diamond", "gems/diamond"), ("redstone", "dusts/redstone")];

const ALIASES: [(&str, &str); 3] = [("golden", "gold"), ("wooden", "wood"), ("aluminium", "aluminum")];

// other states of the same block
const SKIPPED: [&str; 2] = ["lit_", "glowing_"];

fn material(path: &str, affix: Affix) -> Option<&str>
{
    let found: &str = match affix
    {
        Affix::Prefix(prefix) => path.strip_prefix(prefix)?,
        Affix::Suffix(suffix) => path.strip_suffix(suffix)?,
    };

    let plain: bool = !found.is_empty() && found.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    if !plain
    {
        return None;
    }

    Some(ALIASES.iter().find(|(name, _)| *name == found).map_or(found, |(_, alias)| alias))
}

fn tagOf(id: &Identifier, gated: bool, materials: &BTreeSet<String>) -> Option<Identifier>
{
    let path: &str = id.path();
    if SKIPPED.iter().any(|prefix| path.starts_with(prefix))
    {
        return None;
    }

    if let Some((_, tag)) = VANILLA.iter().find(|(name, _)| id.isVanilla() && *name == path)
    {
        return Identifier::parse(&format!("{COMMON}:{tag}")).ok().filter(|_| !gated);
    }

    let claims: BTreeSet<(&str, &str)> = RULES
        .iter()
        .filter(|rule| rule.m_gated == gated)
        .filter_map(|rule| material(path, rule.m_affix).map(|found| (rule.m_kind, found)))
        .filter(|(_, found)| !gated || materials.contains(*found))
        .collect();

    match claims.len()
    {
        0 => None,
        1 => claims
            .into_iter()
            .next()
            .and_then(|(kind, found)| Identifier::parse(&format!("{COMMON}:{kind}/{found}")).ok()),

        _ =>
        {
            let read: Vec<String> = claims.iter().map(|(kind, found)| format!("{kind}/{found}")).collect();
            log::warn(UNIFY, &format!("{id} reads as {}, it joins none of them", read.join(" and ")));
            None
        }
    }
}

fn names(registry: RegistryKind) -> Vec<Identifier>
{
    registry::with(|registries| match registry
    {
        RegistryKind::Block => registries.m_blocks.rows().map(|row| row.m_id.clone()).collect(),
        _ => registries.m_items.rows().map(|row| row.m_id.clone()).collect(),
    })
}

fn materialOf(tag: &Identifier) -> Option<String> { tag.path().split_once('/').map(|(_, found)| found.to_owned()) }

// plain kinds must come first
fn inferRegistry(registry: RegistryKind) -> BTreeMap<Identifier, Vec<Identifier>>
{
    let all: Vec<Identifier> = names(registry);
    let mut tagged: BTreeMap<Identifier, Vec<Identifier>> = BTreeMap::new();
    let mut materials: BTreeSet<String> = BTreeSet::new();

    for gated in [false, true]
    {
        for id in &all
        {
            if let Some(tag) = tagOf(id, gated, &materials)
            {
                tagged.entry(tag).or_default().push(id.clone());
            }
        }

        materials.extend(tagged.keys().filter_map(materialOf));
    }

    tagged
}

fn checkAgainstMods(registry: RegistryKind, inferred: &BTreeMap<Identifier, Vec<Identifier>>)
{
    for (tag, members) in inferred
    {
        let kind: &str = tag.path().split('/').next().unwrap_or_default();

        for member in members
        {
            let explicit: Vec<Identifier> = tags::of(registry, member)
                .into_iter()
                .filter(|other| {
                    other.namespace() == COMMON && other != tag && other.path().starts_with(&format!("{kind}/"))
                })
                .collect();
            if !explicit.is_empty()
            {
                let named: Vec<String> = explicit.iter().map(Identifier::to_string).collect();
                log::warn(
                    UNIFY,
                    &format!(
                        "{registry:?} {member} is tagged {} by its mod but its name reads as {tag}",
                        named.join(", ")
                    ),
                );
            }
        }
    }
}

// must run before tags reach the game
pub fn run()
{
    for registry in [RegistryKind::Item, RegistryKind::Block]
    {
        let inferred: BTreeMap<Identifier, Vec<Identifier>> = inferRegistry(registry);
        checkAgainstMods(registry, &inferred);

        let count: usize = inferred.values().map(Vec::len).sum();
        log::debug(
            UNIFY,
            &format!("{registry:?} names read into {count} memberships of {} shared tags", inferred.len()),
        );

        for (tag, members) in inferred
        {
            tags::add(registry, tag, members, false);
        }
    }
}
