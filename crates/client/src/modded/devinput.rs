use crate::client::Minecraft;
use crate::gui::{GuiButton, GuiContainer, GuiScreen, gui_container};
use game::block::Block;
use game::container::Slot;
use game::entity::{Entity, entity_player};
use game::math::{AxisAlignedBB, EnumMovingObjectType, MovingObjectPosition};
use lwjgl::input::{Keyboard, Mouse};
use std::cell::RefCell;
use std::rc::Rc;

// dev lines that act as the player's own input: aiming, held mouse buttons, hotbar keys and the drop key
mod buttons
{
    pub const ATTACK: i32 = 0;
    pub const USE: i32 = 1;
}

// a block face as offsets from its middle: down, up, north, south, west, east
const FACES: [[f64; 3]; 6] =
    [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
// the share of the way from the middle to a face, just inside it so the ray meets that face and not an edge
const FACE_INSET: f64 = 0.9;
const MIDDLE: f64 = 0.5;

thread_local! {
    // buttons held down by a dev line and the tick each is let go at
    static HELD: RefCell<Vec<(i32, i32)>> = const { RefCell::new(Vec::new()) };
}

// one dev line this file knows, none when the line is someone else's
pub fn run(mc: &Minecraft, words: &[&str]) -> Option<String>
{
    let answer: String = match words
    {
        ["aim", x, y, z, rest @ ..] => aim(mc, [x, y, z], rest.first()),
        ["aimentity", id] => aimEntity(mc, id),
        ["target"] => target(mc),

        ["attack"] =>
        {
            mc.clickMouse(buttons::ATTACK);
            "attacked".to_owned()
        }

        ["mine", ticks] => hold(mc, buttons::ATTACK, ticks),
        ["usefor", ticks] => hold(mc, buttons::USE, ticks),
        ["release"] => release(mc, true),
        ["slot", index] => slot(mc, index),
        ["drop"] => drop(mc),
        ["widgets"] => widgets(mc),
        ["shift", state] => shift(state),
        ["hover", x, y] => hover(mc, x, y),
        _ => return None,
    };

    Some(answer)
}

// lets go of each held button whose tick has come, called every frame
pub fn tick(mc: &Minecraft) { release(mc, false); }

fn player(mc: &Minecraft) -> Result<Rc<Entity>, String> { mc.m_thePlayer.get().ok_or_else(|| "no player".to_owned()) }

// yaw and pitch that look from the eye at the point, the player's own look vector inverted
fn lookAt(player: &Entity, point: [f64; 3]) -> (f32, f32)
{
    let delta: [f64; 3] =
        [point[0] - player.m_posX.get(), point[1] - player.m_posY.get(), point[2] - player.m_posZ.get()];
    let yaw: f64 = (-delta[0]).atan2(delta[2]).to_degrees();
    let pitch: f64 = (-delta[1]).atan2(delta[0].hypot(delta[2])).to_degrees();

    (yaw as f32, pitch as f32)
}

fn turn(player: &Entity, (yaw, pitch): (f32, f32))
{
    player.m_rotationYaw.set(yaw);
    player.m_rotationPitch.set(pitch);
    player.m_prevRotationYaw.set(yaw);
    player.m_prevRotationPitch.set(pitch);
}

fn aim(mc: &Minecraft, at: [&&str; 3], face: Option<&&str>) -> String
{
    let Ok(player) = player(mc)
    else
    {
        return "no player".to_owned();
    };
    let numbers: Option<Vec<i32>> = at.iter().map(|text| text.parse().ok()).collect();
    let Some([x, y, z]) = numbers.as_deref().map(|numbers| [numbers[0], numbers[1], numbers[2]])
    else
    {
        return "aim takes block coordinates".to_owned();
    };

    let (middle, half): ([f64; 3], [f64; 3]) = shape(mc, [x, y, z]);
    let normal: [f64; 3] =
        face.and_then(|face| face.parse::<usize>().ok()).and_then(|face| FACES.get(face)).copied().unwrap_or([0.0; 3]);
    let point: [f64; 3] = std::array::from_fn(|axis| middle[axis] + normal[axis] * half[axis] * FACE_INSET);

    let angles: (f32, f32) = lookAt(&player, point);
    turn(&player, angles);
    format!("aiming at {x} {y} {z} with yaw {:.1} pitch {:.1}", angles.0, angles.1)
}

// the middle and half size of the box the crosshair selects on a block, so slabs and plates are aimed inside their shape
fn shape(mc: &Minecraft, [x, y, z]: [i32; 3]) -> ([f64; 3], [f64; 3])
{
    let cube: ([f64; 3], [f64; 3]) = ([x as f64 + MIDDLE, y as f64 + MIDDLE, z as f64 + MIDDLE], [MIDDLE; 3]);
    let Some(world) = mc.m_theWorld.get()
    else
    {
        return cube;
    };
    let Some(block) = Block::byId(world.getBlockId(x, y, z))
    else
    {
        return cube;
    };

    block.setBlockBoundsBasedOnState(&*world, x, y, z);
    let bounds: Rc<AxisAlignedBB> = block.getSelectedBoundingBoxFromPool(&world, x, y, z);
    let low: [f64; 3] = [bounds.m_minX.get(), bounds.m_minY.get(), bounds.m_minZ.get()];
    let high: [f64; 3] = [bounds.m_maxX.get(), bounds.m_maxY.get(), bounds.m_maxZ.get()];
    (
        std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0),
        std::array::from_fn(|axis| (high[axis] - low[axis]) / 2.0),
    )
}

fn aimEntity(mc: &Minecraft, id: &str) -> String
{
    let (Ok(player), Some(world), Ok(id)) = (player(mc), mc.m_theWorld.get(), id.parse::<i32>())
    else
    {
        return "aimentity takes an entity id in a world".to_owned();
    };
    let Some(entity) = modloader::host::context::entityById(&world, id)
    else
    {
        return format!("no entity {id} on this side");
    };

    let bounds: &game::math::AxisAlignedBB = &entity.m_boundingBox;
    let point: [f64; 3] = [
        (bounds.m_minX.get() + bounds.m_maxX.get()) / 2.0,
        (bounds.m_minY.get() + bounds.m_maxY.get()) / 2.0,
        (bounds.m_minZ.get() + bounds.m_maxZ.get()) / 2.0,
    ];

    let angles: (f32, f32) = lookAt(&player, point);
    turn(&player, angles);
    format!("aiming at entity {id} with yaw {:.1} pitch {:.1}", angles.0, angles.1)
}

// what the crosshair is on, as the last frame found it
fn target(mc: &Minecraft) -> String
{
    let hit: Option<MovingObjectPosition> = mc.m_objectMouseOver.get();
    match hit
    {
        Some(hit) if hit.m_typeOfHit == EnumMovingObjectType::TILE =>
        {
            format!("block {} {} {} face {}", hit.m_blockX, hit.m_blockY, hit.m_blockZ, hit.m_sideHit)
        }

        Some(hit) => format!("entity {}", hit.m_entityHit.map_or(-1, |entity| entity.m_entityId.get())),
        None => "nothing".to_owned(),
    }
}

// a held button goes through the same mouse state and events a real press does
fn hold(mc: &Minecraft, button: i32, ticks: &str) -> String
{
    let Ok(ticks) = ticks.parse::<i32>()
    else
    {
        return format!("hold takes ticks: {ticks}");
    };

    // the window never takes focus offscreen, a real player's click would have given it
    mc.m_inGameHasFocus.set(true);
    mc.m_leftClickCounter.set(0);

    Mouse::inject(button, true);
    HELD.with(|held| held.borrow_mut().push((button, mc.m_ticksRan.get() + ticks)));
    format!("holding button {button} for {ticks} ticks")
}

fn release(mc: &Minecraft, all: bool) -> String
{
    let now: i32 = mc.m_ticksRan.get();
    let due: Vec<i32> = HELD.with(|held| {
        let mut held = held.borrow_mut();
        let due: Vec<i32> = held.iter().filter(|(_, until)| all || *until <= now).map(|(button, _)| *button).collect();
        held.retain(|(_, until)| !all && *until > now);
        due
    });

    for button in &due
    {
        Mouse::inject(*button, false);
    }

    format!("released {} buttons", due.len())
}

// as a number key picks a hotbar slot
fn slot(mc: &Minecraft, index: &str) -> String
{
    let (Ok(player), Ok(index)) = (player(mc), index.parse::<i32>())
    else
    {
        return "slot takes a hotbar index".to_owned();
    };

    entity_player::inventory(&player).m_currentItem.set(index);
    format!("selected slot {index}")
}

// as the drop key does
fn drop(mc: &Minecraft) -> String
{
    let Ok(player) = player(mc)
    else
    {
        return "no player".to_owned();
    };

    player.dropCurrentItem();
    "dropped the held item".to_owned()
}

// shift held for the clicks that follow, as a container reads it for a shift click
fn shift(state: &str) -> String
{
    let down: bool = state == "on";
    Keyboard::hold(Keyboard::KEY_LSHIFT, down);
    format!("shift {}", if down { "held" } else { "let go" })
}

// the cursor over a gui point, which the next frame's screen draw reads for hover tooltips
fn hover(mc: &Minecraft, x: &str, y: &str) -> String
{
    let (Some(screen), Ok(x), Ok(y)) = (mc.m_currentScreen.get(), x.parse::<i32>(), y.parse::<i32>())
    else
    {
        return "hover takes gui coordinates on an open screen".to_owned();
    };

    let (width, height): (i32, i32) = (screen.m_width.get(), screen.m_height.get());
    let (pixelsWide, pixelsHigh): (i32, i32) = (mc.m_displayWidth.get(), mc.m_displayHeight.get());

    // the middle of the gui pixel so EntityRenderer's integer scaling lands back on it
    let pixelX: i32 = (x * pixelsWide + pixelsWide / 2) / width;
    let pixelY: i32 = ((height - 1 - y) * pixelsHigh + pixelsHigh / 2) / height;
    Mouse::place(pixelX, pixelY);
    format!("cursor at {x} {y}")
}

// the open screen's buttons and slots as gui coordinates of their middles, for clicks
fn widgets(mc: &Minecraft) -> String
{
    let Some(screen) = mc.m_currentScreen.get()
    else
    {
        return "no screen".to_owned();
    };

    let buttons: Vec<String> = screen.m_controlList.toVec().iter().map(|button| describe(button)).collect();
    format!("buttons [{}] slots [{}]", buttons.join("; "), slots(&screen).join("; "))
}

fn describe(button: &GuiButton) -> String
{
    let state: &str = if button.m_enabled.get() { "on" } else { "off" };
    format!(
        "{} {},{} {state}",
        button.m_id.get(),
        button.m_xPosition.get() + button.m_width.get() / 2,
        button.m_yPosition.get() + button.m_height.get() / 2
    )
}

fn slots(screen: &GuiScreen) -> Vec<String>
{
    const SLOT_MIDDLE: i32 = 8;

    let Some(container) = screen.tryExt::<GuiContainer>()
    else
    {
        return Vec::new();
    };

    let (left, top): (i32, i32) = gui_container::origin(screen);
    let listed: Vec<Rc<Slot>> = container.m_inventorySlots.m_slots.toVec();
    listed
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            format!(
                "{index} {},{}",
                left + slot.m_xDisplayPosition.get() + SLOT_MIDDLE,
                top + slot.m_yDisplayPosition.get() + SLOT_MIDDLE
            )
        })
        .collect()
}
