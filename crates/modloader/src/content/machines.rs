use crate::content::tags;
use crate::registry::Registries;
use mod_protocol::Identifier;
use mod_protocol::abi::{FluidStack, JobMatch, JobOutput, RegistryKind, StackData};
use mod_protocol::spec::{
    JobFluidSpec, JobInputRule, JobInputSpec, JobOutputSpec, MachineFuelSpec, MachineJobSpec, MachineRecipeSpec,
    MachineSpec,
};
use std::cell::{Ref, RefCell};

// vanilla categories mods may only add workstations to
const VANILLA: [&str; 2] = ["crafting", "smelting"];

#[derive(Clone)]
pub struct Machine
{
    pub m_id: Identifier,
    pub m_spec: MachineSpec,
    pub m_recipes: Vec<MachineRecipeSpec>,
    pub m_jobs: Vec<Job>,
    pub m_fuels: Vec<MachineFuelSpec>,
}

// a job and the inputs that take any item but a tag's members
#[derive(Clone)]
pub struct Job
{
    pub m_spec: MachineJobSpec,
    pub m_rules: Vec<JobInputRule>,
}

impl Job
{
    fn rule(&self, input: usize) -> Option<&JobInputRule>
    {
        self.m_rules.iter().find(|rule| rule.input as usize == input)
    }
}

impl Machine
{
    fn new(id: Identifier, spec: MachineSpec) -> Self
    {
        Self { m_id: id, m_spec: spec, m_recipes: Vec::new(), m_jobs: Vec::new(), m_fuels: Vec::new() }
    }
}

thread_local! {
    // in registration order, which recipe viewers keep for their tabs
    static MACHINES: RefCell<Vec<Machine>> = const { RefCell::new(Vec::new()) };
    static OWN: crate::stash::Stash<Vec<Machine>> = const { crate::stash::Stash::new() };
}

type WireJob = (MachineJobSpec, Vec<JobInputRule>);

// every machine as specs, what a server sends a client so viewers and screens see the server's machines
pub type MachineWire = Vec<(Identifier, MachineSpec, Vec<MachineRecipeSpec>, Vec<WireJob>, Vec<MachineFuelSpec>)>;

pub fn snapshot() -> MachineWire
{
    MACHINES.with(|machines| {
        machines
            .borrow()
            .iter()
            .map(|machine| {
                let jobs: Vec<WireJob> =
                    machine.m_jobs.iter().map(|job| (job.m_spec.clone(), job.m_rules.clone())).collect();
                (machine.m_id.clone(), machine.m_spec.clone(), machine.m_recipes.clone(), jobs, machine.m_fuels.clone())
            })
            .collect()
    })
}

pub fn replace(wire: MachineWire)
{
    let machines: Vec<Machine> = wire
        .into_iter()
        .map(|(id, spec, recipes, jobs, fuels)| {
            let jobs: Vec<Job> = jobs.into_iter().map(|(spec, rules)| Job { m_spec: spec, m_rules: rules }).collect();
            Machine { m_id: id, m_spec: spec, m_recipes: recipes, m_jobs: jobs, m_fuels: fuels }
        })
        .collect();
    let own: Vec<Machine> = MACHINES.with(|slot| slot.replace(machines));
    OWN.with(|stash| stash.keep(own));
}

pub fn restore()
{
    if let Some(own) = OWN.with(crate::stash::Stash::take)
    {
        MACHINES.with(|slot| slot.replace(own));
    }
}

pub fn vanillaNames() -> Vec<String> { VANILLA.iter().map(|name| Identifier::minecraft(name).to_string()).collect() }

fn vanilla(id: &Identifier) -> bool { id.isVanilla() && VANILLA.contains(&id.path()) }

pub fn register(id: Identifier, spec: MachineSpec) -> Result<(), String>
{
    crate::registry::claim(RegistryKind::Machine, &id)?;
    MACHINES.with(|machines| machines.borrow_mut().push(Machine::new(id, spec)));
    Ok(())
}

// a vanilla category gets its row the first time a mod adds a workstation to it
fn with(id: &Identifier, change: impl FnOnce(&mut Machine)) -> Result<(), String>
{
    MACHINES.with(|machines| {
        let mut machines = machines.borrow_mut();
        if !machines.iter().any(|machine| machine.m_id == *id) && vanilla(id)
        {
            machines.push(Machine::new(id.clone(), MachineSpec::default()));
        }

        let machine: &mut Machine = machines
            .iter_mut()
            .find(|machine| machine.m_id == *id)
            .ok_or_else(|| format!("machine {id} is not registered"))?;
        change(machine);
        Ok(())
    })
}

pub fn addRecipe(id: &Identifier, recipe: MachineRecipeSpec) -> Result<(), String>
{
    if vanilla(id)
    {
        return Err(format!("{id} recipes come from the recipe registry"));
    }

    with(id, |machine| machine.m_recipes.push(recipe))
}

pub fn addJob(id: &Identifier, job: MachineJobSpec, rules: Vec<JobInputRule>) -> Result<(), String>
{
    if vanilla(id)
    {
        return Err(format!("{id} runs the recipe registry, not jobs"));
    }

    if let Some(rule) = rules.iter().find(|rule| rule.input as usize >= job.inputs.len())
    {
        return Err(format!("a job rule names input {} of a job with {}", rule.input, job.inputs.len()));
    }

    with(id, |machine| machine.m_jobs.push(Job { m_spec: job, m_rules: rules }))
}

// a modify file drops every job of the machine that makes one of the items
pub fn removeOutputs(id: &Identifier, outputs: &[Identifier]) -> Result<(), String>
{
    with(id, |machine| {
        machine.m_jobs.retain(|job| {
            !job.m_spec.outputs.iter().any(|output| output.item.as_ref().is_some_and(|item| outputs.contains(item)))
        });
    })
}

pub fn addFuel(id: &Identifier, fuel: MachineFuelSpec) -> Result<(), String>
{
    if vanilla(id)
    {
        return Err(format!("{id} burns beta's fuels"));
    }

    with(id, |machine| machine.m_fuels.push(fuel))
}

// an item or tag with meta -1 for any damage, tested against a stack this session's ids name
fn takes(
    registries: &Registries,
    item: Option<&Identifier>,
    tag: Option<&Identifier>,
    meta: i32,
    stack: &StackData,
) -> bool
{
    let damage: bool = meta < 0 || meta == stack.damage;
    let named: bool = match (item, tag)
    {
        (Some(item), _) => registries.itemId(item) == Some(stack.id),
        (None, Some(tag)) =>
        {
            registries.m_items.byNumeric(stack.id).is_some_and(|row| tags::contains(RegistryKind::Item, tag, &row.m_id))
        }
        (None, None) => false,
    };
    damage && named
}

fn fits(registries: &Registries, input: &JobInputSpec, rule: Option<&JobInputRule>, stack: &StackData) -> bool
{
    let named: bool = match rule
    {
        Some(rule) => rule.except.as_ref().is_none_or(|except| !takes(registries, None, Some(except), -1, stack)),
        None => takes(registries, input.item.as_ref(), input.tag.as_ref(), input.meta, stack),
    };
    stack.count >= input.count && named
}

// each job input takes the first stack in order that still leaves every later input a stack of its own
fn assign(registries: &Registries, job: &Job, stacks: &[Option<StackData>]) -> Option<Vec<u32>>
{
    let fitting = |at: usize, input: &JobInputSpec| -> Option<Vec<usize>> {
        let rule: Option<&JobInputRule> = job.rule(at);
        let found: Vec<usize> = stacks
            .iter()
            .enumerate()
            .filter(|(_, stack)| stack.as_ref().is_some_and(|stack| fits(registries, input, rule, stack)))
            .map(|(index, _)| index)
            .collect();
        (!found.is_empty()).then_some(found)
    };
    let choices: Vec<Vec<usize>> =
        job.m_spec.inputs.iter().enumerate().map(|(at, input)| fitting(at, input)).collect::<Option<_>>()?;
    let mut used: Vec<bool> = vec![false; stacks.len()];
    let mut slots: Vec<u32> = Vec::with_capacity(choices.len());

    for (at, choice) in choices.iter().enumerate()
    {
        let index: usize = choice.iter().copied().find(|index| {
            if used[*index]
            {
                return false;
            }

            used[*index] = true;
            used[*index] = coverable(&choices[at + 1..], &used);
            used[*index]
        })?;
        slots.push(index as u32);
    }

    Some(slots)
}

// whether every input can hold an unused stack of its own
fn coverable(choices: &[Vec<usize>], used: &[bool]) -> bool
{
    let mut holders: Vec<Option<usize>> = vec![None; used.len()];
    (0..choices.len()).all(|input| hold(choices, &mut used.to_vec(), &mut holders, input))
}

// takes a stack for the input, an input already holding it moves to another one when it can
fn hold(choices: &[Vec<usize>], tried: &mut [bool], holders: &mut [Option<usize>], input: usize) -> bool
{
    for stack in choices[input].iter().copied()
    {
        if std::mem::replace(&mut tried[stack], true)
        {
            continue;
        }

        let free: bool = holders[stack].is_none_or(|holder| hold(choices, tried, holders, holder));
        if free
        {
            holders[stack] = Some(input);
            return true;
        }
    }

    false
}

fn pours(need: &JobFluidSpec, have: &FluidStack) -> bool
{
    let named: bool = match (&need.fluid, &need.tag)
    {
        (Some(fluid), _) => *fluid == have.fluid,
        (None, Some(tag)) => tags::contains(RegistryKind::Fluid, tag, &have.fluid),
        (None, None) => false,
    };
    named && have.amount >= need.amount
}

// each fluid input names the first given fluid that covers it
fn covered(job: &MachineJobSpec, fluids: &[FluidStack]) -> Option<Vec<FluidStack>>
{
    job.fluid_inputs
        .iter()
        .map(|need| {
            let have: &FluidStack = fluids.iter().find(|have| pours(need, have))?;
            Some(FluidStack { fluid: have.fluid.clone(), amount: need.amount })
        })
        .collect()
}

fn output(registries: &Registries, spec: &JobOutputSpec) -> JobOutput
{
    let stack: Option<StackData> = spec.item.as_ref().and_then(|item| registries.itemId(item)).map(|id| StackData {
        id,
        count: spec.count,
        damage: spec.meta,
    });
    JobOutput { stack, count: spec.count, chance: spec.chance, from_input: spec.from_input, damage: spec.damage }
}

// an output names its fluid, a tag there gives nothing
fn fluidStacks(specs: &[JobFluidSpec]) -> Vec<FluidStack>
{
    specs.iter().filter_map(|spec| Some(FluidStack { fluid: spec.fluid.clone()?, amount: spec.amount })).collect()
}

// the first job in load order the stacks and fluids can run
pub fn matchJob(id: &Identifier, stacks: &[Option<StackData>], fluids: &[FluidStack]) -> Option<JobMatch>
{
    read(|machines| {
        let machine: &Machine = machines.iter().find(|machine| machine.m_id == *id)?;
        crate::registry::with(|registries| {
            machine.m_jobs.iter().enumerate().find_map(|(index, ruled)| {
                let job: &MachineJobSpec = &ruled.m_spec;
                let slots: Vec<u32> = assign(registries, ruled, stacks)?;
                let poured: Vec<FluidStack> = covered(job, fluids)?;
                let duration: i32 = if job.duration_from_fuel
                {
                    let first: &StackData = slots.first().and_then(|slot| stacks[*slot as usize].as_ref())?;
                    fuelValue(registries, machine, first, true)
                }
                else
                {
                    job.duration
                };

                Some(JobMatch {
                    index: index as u32,
                    slots,
                    inputs: job.inputs.clone(),
                    outputs: job.outputs.iter().map(|spec| output(registries, spec)).collect(),
                    fluid_inputs: poured,
                    fluid_outputs: fluidStacks(&job.fluid_outputs),
                    duration,
                    energy_in: job.energy_in.clone(),
                    energy_out: job.energy_out.clone(),
                })
            })
        })
    })
}

// the machine's own entry for the stack, else with furnace its furnace burn time
fn fuelValue(registries: &Registries, machine: &Machine, stack: &StackData, furnace: bool) -> i32
{
    let own: Option<i32> = machine
        .m_fuels
        .iter()
        .find(|fuel| takes(registries, fuel.item.as_ref(), fuel.tag.as_ref(), fuel.meta, stack))
        .map(|fuel| fuel.value);

    match own
    {
        Some(value) => value,
        None if furnace =>
        {
            game::tileentity::tile_entity_furnace::getItemBurnTime(crate::host::context::stackFrom(stack))
        }
        None => 0,
    }
}

pub fn fuel(id: &Identifier, stack: &StackData, furnace: bool) -> i32
{
    read(|machines| {
        let Some(machine) = machines.iter().find(|machine| machine.m_id == *id)
        else
        {
            return 0;
        };

        crate::registry::with(|registries| fuelValue(registries, machine, stack, furnace))
    })
}

pub fn addWorkstation(id: &Identifier, item: Identifier) -> Result<(), String>
{
    with(id, |machine| machine.m_spec.workstations.push(item))
}

pub fn read<T>(reader: impl FnOnce(&[Machine]) -> T) -> T
{
    MACHINES.with(|machines| {
        let machines: Ref<Vec<Machine>> = machines.borrow();
        reader(&machines)
    })
}

// puts the machines back as they were, for a mod that fails while loading
pub(crate) fn checkpoint() -> impl FnOnce()
{
    let saved: Vec<Machine> = MACHINES.with(|machines| machines.borrow().clone());
    move || MACHINES.with(|machines| *machines.borrow_mut() = saved)
}
