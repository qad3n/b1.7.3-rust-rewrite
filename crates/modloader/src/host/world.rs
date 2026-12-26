use super::context::{self, entityInfo, stackData, stackFrom};
use super::{area, ok, unit, whole};
use crate::network::loader;
use crate::network::loader::{Particle, Sound};
use crate::state::ModRuntime;
use crate::tiles::{self, ModTileExt};
use game::container::Container;
use game::damage::DamageSource;
use game::entity::{Entity, entity_living, entity_player};
use game::inventory::{IInventory, InventoryPlayer};
use game::item::ItemStack;
use game::math::vec3d::Vec3D;
use game::math::{AxisAlignedBB, MovingObjectPosition};
use game::tileentity::TileEntity;
use game::world::{World, WorldInfo};
use mod_protocol::Identifier;
use mod_protocol::abi::{
    BlockInfo, BlockPos, EntityField, EntityRequest, HostCall, HostReply, InventoryRequest, PlayerRequest,
    RegistryRequest, ScreenRequest, StackRef, StoredRequest, WorldRequest, WorldgenRequest,
};
use std::cell::RefMut;
use std::collections::BTreeMap;
use std::rc::Rc;

// ItemDye's bone meal damage
const BONE_MEAL: i32 = 15;

fn world(dimension: i32) -> Result<Rc<World>, String>
{
    context::world(dimension).ok_or_else(|| format!("dimension {dimension} is not loaded"))
}

// a mirroring client forces hard on its own world so it answers the value the server sent
fn difficulty(world: &World) -> Result<i32, String>
{
    if !world.m_multiplayerWorld.get()
    {
        return Ok(world.m_difficultySetting.get());
    }

    loader::serverDifficulty().ok_or_else(|| "the server has not sent its difficulty".to_owned())
}

fn entity(dimension: i32, id: i32) -> Result<Rc<Entity>, String>
{
    context::entityIn(dimension, id).ok_or_else(|| format!("no entity {id} in dimension {dimension}"))
}

// players are looked up in every loaded world, a guest only knows their entity id
pub(crate) fn player(id: i32) -> Result<Rc<Entity>, String>
{
    context::worlds()
        .iter()
        .flat_map(|world| world.m_playerEntities.toVec())
        .find(|player| player.m_entityId.get() == id)
        .ok_or_else(|| format!("no player with entity id {id}"))
}

// a registered entity id such as minecraft:pig becomes the save key the spawner stores, other names pass through
fn spawnerKey(entity: String) -> String
{
    let key: Option<String> = Identifier::parse(&entity).ok().and_then(|id| {
        crate::registry::with(|registries| registries.m_entities.get(&id).map(|row| row.m_value.m_saveKey.clone()))
    });
    key.unwrap_or(entity)
}

fn modTile(dimension: i32, pos: BlockPos) -> Result<Rc<TileEntity>, String>
{
    let tile: Rc<TileEntity> = world(dimension)?
        .getBlockTileEntity(pos.x, pos.y, pos.z)
        .ok_or_else(|| format!("no tile entity at {pos:?}"))?;

    if tile.tryExt::<ModTileExt>().is_none()
    {
        return Err(format!("the tile entity at {pos:?} is not a mod tile entity"));
    }

    if !tiles::placed(&tile)
    {
        return Err(format!("no tile entity at {pos:?}, the one left there lost its block"));
    }

    Ok(tile)
}

// an empty value removes the slot, so a cleared attachment leaves no trace in the save
fn setAttachment(slots: &std::cell::RefCell<common::nbt::attachments::Attachments>, owner: &str, data: Vec<u8>)
{
    let mut slots: RefMut<BTreeMap<String, Vec<u8>>> = slots.borrow_mut();

    if data.is_empty()
    {
        slots.remove(owner);
    }
    else
    {
        slots.insert(owner.to_owned(), data);
    }
}

fn stackAt(at: StackRef) -> Result<Rc<game::item::ItemStack>, String>
{
    whole::Place::at(at)?.get().ok_or_else(|| format!("no stack at {at:?}"))
}

// any tile with an inventory, a mod tile or a vanilla chest, furnace or dispenser
pub(crate) fn inventoryTile(dimension: i32, pos: BlockPos) -> Result<Rc<TileEntity>, String>
{
    world(dimension)?
        .getBlockTileEntity(pos.x, pos.y, pos.z)
        .filter(|tile| tile.instanceOf("IInventory"))
        .ok_or_else(|| format!("no inventory at {pos:?}"))
}

// another state of the block already there rewrites only its metadata as vanilla flips a lever so its tile entity stays
fn writeState(world: &Rc<World>, pos: BlockPos, block: i32, meta: i32, notify: bool) -> bool
{
    let BlockPos { x, y, z } = pos;
    let same: bool = world.getBlockId(x, y, z) == block;

    match (same, notify)
    {
        (false, true) => world.setBlockAndMetadataWithNotify(x, y, z, block, meta),
        (false, false) => world.setBlockAndMetadata(x, y, z, block, meta),
        (true, true) =>
        {
            let changed: bool = world.getBlockMetadata(x, y, z) != meta;
            world.setBlockMetadataWithNotify(x, y, z, meta);
            changed
        }

        (true, false) => world.getBlockMetadata(x, y, z) != meta && world.setBlockMetadata(x, y, z, meta),
    }
}

fn blockInfo(block: &Rc<game::block::Block>) -> BlockInfo
{
    BlockInfo {
        opacity: game::block::Block::lightOpacity(block.m_blockID),
        light: game::block::Block::lightValue(block.m_blockID),
        hardness: block.m_blockHardness.get(),
        opaque: block.isOpaqueCube(),
        solid: block.m_blockMaterial.isSolid(),
        liquid: block.m_blockMaterial.getIsLiquid(),
        replaceable: block.m_blockMaterial.getIsGroundCover(),
    }
}

fn living(entity: &Entity) -> Option<&game::entity::entity_living::LivingFields>
{
    entity.instanceOf("EntityLiving").then(|| game::entity::entity_living::fields(entity))
}

fn creature(entity: &Entity) -> Option<&game::entity::entity_creature::CreatureFields>
{
    entity.instanceOf("EntityCreature").then(|| game::entity::entity_creature::fields(entity))
}

fn mob(entity: &Entity) -> Option<&game::entity::entity_mob::MobFields>
{
    entity.instanceOf("EntityMob").then(|| game::entity::entity_mob::fields(entity))
}

fn dropped(entity: &Entity) -> Option<&game::entity::entity_item::ItemFields> { entity.m_ext.asAny().downcast_ref() }

// a minecart's kind, -1 for any other entity
fn minecartType(entity: &Entity) -> i32
{
    if !entity.instanceOf("EntityMinecart")
    {
        return -1;
    }

    game::entity::entity_minecart::fields(entity).m_minecartType.get()
}

fn movingBlock(entity: &Entity) -> Option<&game::entity::entity_falling_sand::FallingSandFields>
{
    entity.instanceOf("EntityFallingSand").then(|| game::entity::entity_falling_sand::fields(entity))
}

mod shot
{
    pub const NOBODY: i32 = -1;
    pub const NOT_A_PROJECTILE: i32 = -2;
    pub const THROWN: [&str; 3] = ["EntitySnowball", "EntityEgg", "EntityFireball"];
}

fn shooter(entity: &Entity) -> i32
{
    let owner: Option<Rc<Entity>> = if entity.instanceOf("EntityArrow")
    {
        game::entity::entity_arrow::fields(entity).m_owner.get()
    }
    else if shot::THROWN.iter().any(|class| entity.instanceOf(class))
    {
        game::entity::entity_snowball::throwable(entity).m_thrower.get()
    }
    else
    {
        return shot::NOT_A_PROJECTILE;
    };

    owner.map_or(shot::NOBODY, |owner| owner.m_entityId.get())
}

fn setShooter(entity: &Entity, id: i32)
{
    let owner: Option<Rc<Entity>> =
        entity.m_worldObj.get().and_then(|world| context::entityIn(context::dimension(&world), id));

    if entity.instanceOf("EntityArrow")
    {
        let arrow: &game::entity::entity_arrow::ArrowFields = game::entity::entity_arrow::fields(entity);
        // EntityArrow's player constructor, only a player's arrow can be picked up
        arrow.m_doesArrowBelongToPlayer.set(owner.as_ref().is_some_and(|owner| owner.instanceOf("EntityPlayer")));
        arrow.m_owner.set(owner);
    }
    else if shot::THROWN.iter().any(|class| entity.instanceOf(class))
    {
        game::entity::entity_snowball::throwable(entity).m_thrower.set(owner);
    }
}

fn entityField(entity: &Rc<Entity>, field: EntityField) -> HostReply
{
    match field
    {
        EntityField::FallDistance => HostReply::Float(entity.m_fallDistance.get()),
        EntityField::OnGround => HostReply::Bool(entity.m_onGround.get()),
        EntityField::Sneaking => HostReply::Bool(entity.isSneaking()),
        EntityField::InWater => HostReply::Bool(entity.m_inWater.get()),
        EntityField::Riding => HostReply::Bool(entity.m_ridingEntity.get().is_some()),
        EntityField::FireTicks => HostReply::Float(entity.m_fire.get() as f32),
        EntityField::Air => HostReply::Float(entity.m_air.get() as f32),
        EntityField::TicksExisted => HostReply::Float(entity.m_ticksExisted.get() as f32),

        EntityField::RidingId =>
        {
            HostReply::Float(entity.m_ridingEntity.get().map_or(-1, |other| other.m_entityId.get()) as f32)
        }

        EntityField::RiderId =>
        {
            HostReply::Float(entity.m_riddenByEntity.get().map_or(-1, |other| other.m_entityId.get()) as f32)
        }

        // a server reads a remote player's input from what its client sent
        EntityField::MoveForward => HostReply::Float(
            crate::movement::input(entity)
                .map_or_else(|| living(entity).map_or(0.0, |fields| fields.m_moveForward.get()), |input| input.forward),
        ),
        EntityField::MoveStrafe => HostReply::Float(
            crate::movement::input(entity)
                .map_or_else(|| living(entity).map_or(0.0, |fields| fields.m_moveStrafing.get()), |input| input.strafe),
        ),
        EntityField::Jumping => HostReply::Bool(
            crate::movement::input(entity)
                .map_or_else(|| living(entity).is_some_and(|fields| fields.m_isJumping.get()), |input| input.jumping),
        ),
        EntityField::Yaw => HostReply::Float(entity.m_rotationYaw.get()),
        EntityField::Pitch => HostReply::Float(entity.m_rotationPitch.get()),

        EntityField::InLava => HostReply::Bool(entity.handleLavaMovement()),
        EntityField::Slipperiness => HostReply::Float(entity_living::groundSlipperiness(entity, &entity.world())),
        EntityField::TargetId => HostReply::Float(
            creature(entity)
                .and_then(|fields| fields.m_playerToAttack.get())
                .map_or(-1, |target| target.m_entityId.get()) as f32,
        ),

        EntityField::AttackStrength =>
        {
            HostReply::Float(mob(entity).map_or(0, |fields| fields.m_attackStrength.get()) as f32)
        }

        EntityField::Width => HostReply::Float(entity.m_width.get()),
        EntityField::Height => HostReply::Float(entity.m_height.get()),

        EntityField::SwingProgress =>
        {
            HostReply::Float(living(entity).map_or(0.0, |fields| fields.m_swingProgress.get()))
        }

        EntityField::Block => HostReply::Float(movingBlock(entity).map_or(0, |fields| fields.m_blockID.get()) as f32),
        EntityField::Collided => HostReply::Bool(entity.m_isCollided.get()),
        EntityField::Health => HostReply::Float(living(entity).map_or(0, |fields| fields.m_health.get()) as f32),
        EntityField::Bottom => HostReply::Float(entity.m_boundingBox.m_minY.get() as f32),
        EntityField::MoveSpeed => HostReply::Float(living(entity).map_or(0.0, |fields| fields.m_moveSpeed.get())),
        EntityField::StepHeight => HostReply::Float(entity.m_stepHeight.get()),
        EntityField::MaxHealth => HostReply::Float(game::attribute::maxHealth(entity) as f32),
        EntityField::DeathTime => HostReply::Float(living(entity).map_or(0, |fields| fields.m_deathTime.get()) as f32),

        EntityField::BlockMeta =>
        {
            HostReply::Float(movingBlock(entity).map_or(0, |fields| fields.m_metadata.get()) as f32)
        }

        EntityField::Invisible => HostReply::Bool(entity.m_invisible.get()),

        EntityField::ItemInUse =>
        {
            HostReply::Float(entity.m_ext.player().map_or(0, |player| player.m_itemInUseCount.get()) as f32)
        }

        EntityField::Shooter => HostReply::Float(shooter(entity) as f32),
        EntityField::PickupDelay =>
        {
            HostReply::Float(dropped(entity).map_or(0, |fields| fields.m_delayBeforeCanPickup.get()) as f32)
        }

        EntityField::MinecartType => HostReply::Float(minecartType(entity) as f32),
        EntityField::Seat => HostReply::Float(game::entity::seat(entity) as f32),
        EntityField::BodyYaw => HostReply::Float(living(entity).map_or(0.0, |fields| fields.m_renderYawOffset.get())),
        EntityField::Fuse => HostReply::Float(crate::entities::fuse(entity) as f32),
    }
}

// a dead entity stays dead as beta's heal leaves it, a server ignores the respawn of a player whose health came back
fn setHealth(fields: &game::entity::entity_living::LivingFields, health: i32)
{
    if fields.m_health.get() <= 0 && 0 < health
    {
        return;
    }

    fields.m_health.set(health);
}

// riding is read only, a mount changes through the riding api
fn setEntityField(entity: &Rc<Entity>, field: EntityField, value: f64) -> Result<(), String>
{
    let readOnly: bool = matches!(
        field,
        EntityField::Riding
            | EntityField::RidingId
            | EntityField::RiderId
            | EntityField::InLava
            | EntityField::Slipperiness
            | EntityField::SwingProgress
            | EntityField::Collided
            | EntityField::Bottom
            | EntityField::ItemInUse
            | EntityField::MinecartType
    );
    if readOnly
    {
        return Err(format!("entity field {field:?} is read only"));
    }

    if field == EntityField::Block
    {
        context::knownBlock(value as i32)?;
    }

    let drawn: bool = matches!(field, EntityField::Block | EntityField::BlockMeta | EntityField::Fuse)
        && entityField(entity, field) != HostReply::Float(value as i32 as f32);

    match field
    {
        EntityField::FallDistance => entity.m_fallDistance.set(value as f32),
        EntityField::OnGround => entity.m_onGround.set(value > 0.0),
        EntityField::Sneaking => entity.setSneaking(value > 0.0),
        EntityField::InWater => entity.m_inWater.set(value > 0.0),
        EntityField::Riding =>
        {}
        EntityField::FireTicks => entity.m_fire.set(value as i32),
        EntityField::Air => entity.m_air.set(value as i32),
        EntityField::TicksExisted => entity.m_ticksExisted.set(value as i32),
        EntityField::RidingId | EntityField::RiderId =>
        {}
        EntityField::MoveForward =>
        {
            living(entity).into_iter().for_each(|fields| fields.m_moveForward.set(value as f32))
        }

        EntityField::MoveStrafe =>
        {
            living(entity).into_iter().for_each(|fields| fields.m_moveStrafing.set(value as f32))
        }

        EntityField::Jumping => living(entity).into_iter().for_each(|fields| fields.m_isJumping.set(value > 0.0)),
        EntityField::Yaw => entity.m_rotationYaw.set(value as f32),
        EntityField::Pitch => entity.m_rotationPitch.set(value as f32),
        EntityField::InLava | EntityField::Slipperiness =>
        {}

        EntityField::TargetId =>
        {
            if let Some(fields) = creature(entity)
            {
                let target: Option<Rc<Entity>> =
                    entity.m_worldObj.get().and_then(|world| context::entityById(&world, value as i32));
                fields.m_playerToAttack.set(target);
            }
        }

        EntityField::AttackStrength =>
        {
            mob(entity).into_iter().for_each(|fields| fields.m_attackStrength.set(value as i32))
        }

        EntityField::Width => entity.setSize(value as f32, entity.m_height.get()),
        EntityField::Height => entity.setSize(entity.m_width.get(), value as f32),
        EntityField::SwingProgress =>
        {}
        EntityField::Block => movingBlock(entity).into_iter().for_each(|fields| fields.m_blockID.set(value as i32)),
        EntityField::Collided | EntityField::Bottom =>
        {}
        EntityField::Health => living(entity).into_iter().for_each(|fields| setHealth(fields, value as i32)),
        EntityField::MoveSpeed => living(entity).into_iter().for_each(|fields| fields.m_moveSpeed.set(value as f32)),
        EntityField::StepHeight => entity.m_stepHeight.set(value as f32),
        EntityField::MaxHealth => crate::attributes::setMaxHealth(entity, value as i32),
        EntityField::Invisible => entity.m_invisible.set(value != 0.0),
        EntityField::ItemInUse =>
        {}
        EntityField::Shooter => setShooter(entity, value as i32),
        EntityField::DeathTime => living(entity).into_iter().for_each(|fields| fields.m_deathTime.set(value as i32)),

        EntityField::BlockMeta =>
        {
            movingBlock(entity).into_iter().for_each(|fields| fields.m_metadata.set(value as i32))
        }
        EntityField::PickupDelay =>
        {
            dropped(entity).into_iter().for_each(|fields| fields.m_delayBeforeCanPickup.set(value as i32))
        }

        EntityField::MinecartType =>
        {}
        EntityField::Seat => crate::entities::setSeat(entity, value),
        EntityField::BodyYaw =>
        {
            living(entity).into_iter().for_each(|fields| fields.m_renderYawOffset.set(value as f32))
        }

        EntityField::Fuse => crate::entities::setFuse(entity, value as i32),
    }

    if drawn
    {
        crate::entities::syncMovingBlock(entity);
    }

    Ok(())
}

fn heldStack(player: &Rc<Entity>) -> Option<Rc<ItemStack>> { entity_player::inventory(player).getCurrentItem() }

pub(crate) fn handle(runtime: &Rc<ModRuntime>, call: HostCall) -> HostReply
{
    match call
    {
        HostCall::World(WorldRequest::IsAuthority { world: dimension }) =>
        {
            ok(world(dimension), |world| HostReply::Bool(crate::side::isAuthority(&world)))
        }

        HostCall::World(WorldRequest::GetBlock { world: dimension, pos }) =>
        {
            ok(world(dimension), |world| HostReply::Int(world.getBlockId(pos.x, pos.y, pos.z)))
        }

        HostCall::World(WorldRequest::Height { world: dimension, x, z }) =>
        {
            ok(world(dimension), |world| HostReply::Int(world.getHeightValue(x, z)))
        }

        HostCall::Stored(StoredRequest::SyncedData { world: dimension, id }) =>
        {
            ok(entity(dimension, id), |entity| HostReply::Bytes(crate::entities::synced(&entity, runtime.id())))
        }
        // only the dedicated server broadcasts, single player and a client keep the bytes local
        HostCall::Stored(StoredRequest::SetSyncedData { world: dimension, id, data }) =>
        {
            unit(entity(dimension, id).map(|entity| crate::entities::publishSynced(&entity, runtime.id(), data)))
        }

        HostCall::Worldgen(WorldgenRequest::PlaceFeature { feature, world: dimension, pos, seed }) => ok(
            world(dimension).and_then(|world| crate::content::features::place(&world, &feature, pos, seed)),
            HostReply::Bool,
        ),

        HostCall::Entity(EntityRequest::Accessories { world: dimension, entity: id }) =>
        {
            ok(entity(dimension, id), |entity| HostReply::Accessories(crate::content::accessories::worn(&entity)))
        }

        HostCall::Entity(EntityRequest::SetAccessory { world: dimension, entity: id, slot, stack }) => unit(
            entity(dimension, id).and_then(|entity| crate::content::accessories::set(&entity, &slot, stack.as_ref())),
        ),

        HostCall::Entity(EntityRequest::AccessoryWhole { world: dimension, entity: id, slot }) =>
        {
            let worn: Result<Option<mod_protocol::abi::WholeStack>, String> =
                entity(dimension, id).and_then(|entity| crate::content::accessories::wornWhole(&entity, &slot));
            ok(worn, HostReply::Whole)
        }

        HostCall::Entity(EntityRequest::SetAccessoryWhole { world: dimension, entity: id, slot, whole }) =>
        {
            unit(entity(dimension, id).and_then(|entity| crate::content::accessories::setWhole(&entity, &slot, whole)))
        }

        HostCall::Player(PlayerRequest::SwapAccessory { player: id, slot }) =>
        {
            ok(player(id).and_then(|player| crate::content::accessories::swap(&player, &slot)), HostReply::Bool)
        }

        HostCall::Entity(EntityRequest::EntityField { world: dimension, id, field }) =>
        {
            ok(entity(dimension, id), |entity| entityField(&entity, field))
        }

        HostCall::Entity(EntityRequest::SetEntityField { world: dimension, id, field, value }) =>
        {
            unit(entity(dimension, id).and_then(|entity| setEntityField(&entity, field, value)))
        }

        HostCall::World(WorldRequest::RayTrace { world: dimension, from, to, liquids }) =>
        {
            ok(world(dimension), |world| {
                let start: Rc<Vec3D> = game::math::Vec3D::createVector(from[0], from[1], from[2]);
                let end: Rc<Vec3D> = game::math::Vec3D::createVector(to[0], to[1], to[2]);
                HostReply::Hit(world.rayTraceBlocks_do(&start, &end, liquids).map(|hit| mod_protocol::abi::RayHit {
                    pos: BlockPos::new(hit.m_blockX, hit.m_blockY, hit.m_blockZ),
                    face: hit.m_sideHit,
                    point: [hit.m_hitVec.x(), hit.m_hitVec.y(), hit.m_hitVec.z()],
                }))
            })
        }

        HostCall::Entity(EntityRequest::EntitiesAlong { world: dimension, from, to, radius, exclude }) =>
        {
            let bounded: Result<(), String> = area::check(from, to).and_then(|()| area::radius(radius));
            ok(bounded.and_then(|()| world(dimension)), |world| {
                let start: Rc<Vec3D> = game::math::Vec3D::createVector(from[0], from[1], from[2]);
                let end: Rc<Vec3D> = game::math::Vec3D::createVector(to[0], to[1], to[2]);
                let sweep: Rc<AxisAlignedBB> = AxisAlignedBB::getBoundingBoxFromPool(
                    from[0].min(to[0]),
                    from[1].min(to[1]),
                    from[2].min(to[2]),
                    from[0].max(to[0]),
                    from[1].max(to[1]),
                    from[2].max(to[2]),
                )
                .expand(radius + 1.0, radius + 1.0, radius + 1.0);

                let mut hits: Vec<(f64, Rc<Entity>)> = world
                    .getEntitiesWithinAABB("Entity", &sweep)
                    .into_iter()
                    .filter(|entity| Some(entity.m_entityId.get()) != exclude && entity.canBeCollidedWith())
                    .filter_map(|entity| {
                        let hit: MovingObjectPosition =
                            entity.m_boundingBox.expand(radius, radius, radius).clip(&start, &end)?;
                        Some((start.distanceTo(&hit.m_hitVec), entity))
                    })
                    .collect();
                hits.sort_by(|a, b| a.0.total_cmp(&b.0));
                HostReply::Entities(hits.iter().map(|(_, entity)| entityInfo(entity)).collect())
            })
        }

        HostCall::Entity(EntityRequest::Mount { world: dimension, id, vehicle }) =>
        {
            unit(entity(dimension, id).and_then(|rider| {
                let vehicle: Option<Rc<Entity>> = match vehicle
                {
                    Some(vehicle) => Some(entity(dimension, vehicle).or_else(|_| player(vehicle))?),
                    None => None,
                };
                rider.mountEntity(vehicle.as_ref());
                Ok(())
            }))
        }

        HostCall::Registry(RegistryRequest::BlockInfo { block }) =>
        {
            HostReply::BlockInfo(context::blockById(block).map(|block| blockInfo(&block)))
        }

        HostCall::World(WorldRequest::GetMeta { world: dimension, pos }) =>
        {
            ok(world(dimension), |world| HostReply::Int(world.getBlockMetadata(pos.x, pos.y, pos.z)))
        }

        HostCall::World(WorldRequest::SetBlock { world: dimension, pos, block, meta, notify }) =>
        {
            ok(context::knownBlock(block).and_then(|()| world(dimension)), |world| {
                let changed: bool = if notify
                {
                    world.setBlockAndMetadataWithNotify(pos.x, pos.y, pos.z, block, meta)
                }
                else
                {
                    world.setBlockAndMetadata(pos.x, pos.y, pos.z, block, meta)
                };
                HostReply::Bool(changed)
            })
        }

        HostCall::Player(PlayerRequest::SetItemInUse { player: id, ticks }) => unit(player(id).and_then(|player| {
            let held: Rc<game::item::ItemStack> =
                entity_player::inventory(&player).getCurrentItem().ok_or("the player holds nothing to use")?;
            entity_player::setItemInUse(&player, &held, ticks);
            Ok(())
        })),
        HostCall::Player(PlayerRequest::StopUsingItem { player: id }) =>
        {
            unit(player(id).map(|player| entity_player::stopUsingItem(&player)))
        }
        HostCall::Player(PlayerRequest::DigSpeed { player: id, block }) => ok(
            player(id).and_then(|player| {
                context::blockById(block).map(|block| (player, block)).ok_or(format!("no block {block}"))
            }),
            |(player, block)| {
                HostReply::Float(game::entity::entity_player::getCurrentPlayerStrVsBlock(&player, &block))
            },
        ),
        HostCall::Player(PlayerRequest::ToolSpeed { player: id, block }) => ok(
            player(id).and_then(|player| {
                context::blockById(block).map(|block| (player, block)).ok_or(format!("no block {block}"))
            }),
            |(player, block)| HostReply::Float(entity_player::inventory(&player).getStrVsBlock(&block)),
        ),
        HostCall::Worldgen(WorldgenRequest::SetBiome { world: dimension, x, z, biome }) =>
        {
            unit(world(dimension).and_then(|world| crate::biomes::setBiome(&world, x, z, biome)))
        }

        HostCall::World(WorldRequest::Weather { world: dimension, raining, thundering, ticks }) =>
        {
            ok(world(dimension), |world| {
                let info: Rc<WorldInfo> = world.worldInfo();
                info.setRaining(raining);
                info.setRainTime(ticks);
                info.setThundering(raining && thundering);
                info.setThunderTime(ticks);
                HostReply::Unit
            })
        }

        HostCall::World(WorldRequest::SwapBlock { world: dimension, pos, block, meta }) =>
        {
            ok(world(dimension).and_then(|world| tiles::swap(&world, pos, block, meta)), HostReply::Bool)
        }
        HostCall::World(WorldRequest::BlockState { world: dimension, pos }) => ok(world(dimension), |world| {
            let block: i32 = world.getBlockId(pos.x, pos.y, pos.z);
            HostReply::State(crate::states::describe(block, world.getBlockMetadata(pos.x, pos.y, pos.z)))
        }),

        HostCall::World(WorldRequest::SetBlockState { world: dimension, pos, state, notify }) =>
        {
            let target: Result<(i32, i32), String> =
                crate::states::resolve(&state).ok_or_else(|| format!("{} is not a registered block", state.block));
            ok(world(dimension).and_then(|world| target.map(|target| (world, target))), |(world, (block, meta))| {
                HostReply::Bool(writeState(&world, pos, block, meta, notify))
            })
        }

        HostCall::World(WorldRequest::BlockEffect { world: dimension, pos, block, meta }) =>
        {
            unit(context::knownBlock(block).and_then(|()| world(dimension)).map(|world| {
                world.doEvent(game::block::BREAK_EVENT, pos.x, pos.y, pos.z, game::block::packBreak(block, meta));
            }))
        }

        HostCall::World(WorldRequest::DropBlockItems { world: dimension, pos, block, meta }) =>
        {
            unit(world(dimension).and_then(|world| {
                let block: Rc<game::block::Block> =
                    context::blockById(block).ok_or_else(|| format!("no block {block}"))?;
                block.dropBlockAsItem(&world, pos.x, pos.y, pos.z, meta);
                Ok(())
            }))
        }

        HostCall::World(WorldRequest::SetMeta { world: dimension, pos, meta }) => unit(world(dimension).map(|world| {
            world.setBlockMetadataWithNotify(pos.x, pos.y, pos.z, meta);
        })),

        HostCall::World(WorldRequest::NotifyNeighbors { world: dimension, pos, block }) =>
        {
            unit(context::knownBlock(block).and_then(|()| world(dimension)).map(|world| {
                world.notifyBlocksOfNeighborChange(pos.x, pos.y, pos.z, block);
            }))
        }

        HostCall::World(WorldRequest::ScheduleTick { world: dimension, pos, block, delay }) =>
        {
            unit(world(dimension).map(|world| {
                world.scheduleBlockUpdate(pos.x, pos.y, pos.z, block, delay);
            }))
        }

        HostCall::World(WorldRequest::MarkForRender { world: dimension, pos }) => unit(world(dimension).map(|world| {
            world.markBlockNeedsUpdate(pos.x, pos.y, pos.z);
        })),

        HostCall::World(WorldRequest::Light { world: dimension, pos }) =>
        {
            ok(world(dimension), |world| HostReply::Int(world.getBlockLightValue(pos.x, pos.y, pos.z)))
        }

        HostCall::World(WorldRequest::IsPowered { world: dimension, pos }) =>
        {
            ok(world(dimension), |world| HostReply::Bool(world.isBlockIndirectlyGettingPowered(pos.x, pos.y, pos.z)))
        }

        HostCall::World(WorldRequest::WorldTime { world: dimension }) =>
        {
            ok(world(dimension), |world| HostReply::Long(world.getWorldTime()))
        }

        HostCall::World(WorldRequest::WorldRandom { world: dimension, bound }) =>
        {
            ok(world(dimension), |world| HostReply::Int(world.m_rand.nextIntBounded(bound.max(1))))
        }

        HostCall::Stored(StoredRequest::TileData { world: dimension, pos }) =>
        {
            ok(modTile(dimension, pos), |tile| HostReply::Bytes(tiles::ext(&tile).m_data.borrow().clone()))
        }

        HostCall::Stored(StoredRequest::SetTileData { world: dimension, pos, data }) =>
        {
            unit(modTile(dimension, pos).map(|tile| {
                // a machine that stores the same state every tick costs no save and no packet
                let changed: bool = *tiles::ext(&tile).m_data.borrow() != data;
                if changed
                {
                    *tiles::ext(&tile).m_data.borrow_mut() = data;
                    tile.onInventoryChanged();
                    crate::attach::tileDataChanged(dimension, pos);
                }
            }))
        }

        HostCall::Stored(StoredRequest::Fetch { holder, name }) =>
        {
            ok(crate::attach::fetch(holder, &name), HostReply::Stored)
        }
        HostCall::Stored(StoredRequest::Store { holder, name, data }) =>
        {
            unit(crate::attach::store(runtime.id(), holder, &name, data))
        }

        HostCall::Inventory(InventoryRequest::TileSlot { world: dimension, pos, slot }) =>
        {
            ok(inventoryTile(dimension, pos), |tile| {
                HostReply::Stack(context::stackIn(&*tile, slot).map(|stack| stackData(&stack)))
            })
        }

        HostCall::Inventory(InventoryRequest::SetTileSlot { world: dimension, pos, slot, stack }) =>
        {
            unit(inventoryTile(dimension, pos).and_then(|tile| context::setStackIn(&*tile, slot, stack.as_ref())))
        }

        HostCall::Entity(EntityRequest::SpawnItem { world: dimension, pos, stack }) =>
        {
            unit(world(dimension).and_then(|world| {
                let stack: Rc<ItemStack> = stackFrom(&stack).ok_or("cannot spawn an empty or unknown stack")?;
                let item: Rc<Entity> = game::entity::entity_item::create(&world, pos[0], pos[1], pos[2], stack);
                game::entity::entity_item::fields(&item).m_delayBeforeCanPickup.set(10);
                world.entityJoinedWorld(&item);
                Ok(())
            }))
        }
        HostCall::Entity(EntityRequest::SpawnEntity { world: dimension, kind, pos, data }) =>
        {
            ok(world(dimension).and_then(|world| crate::entities::spawn(&world, &kind, pos, data)), HostReply::Int)
        }

        HostCall::Entity(EntityRequest::Entity { world: dimension, id }) =>
        {
            HostReply::Entity(context::entityIn(dimension, id).map(|entity| entityInfo(&entity)))
        }

        HostCall::Entity(EntityRequest::Uid { world: dimension, id }) =>
        {
            ok(entity(dimension, id), |entity| HostReply::Uid(crate::entities::uid(&entity)))
        }

        HostCall::Entity(EntityRequest::ByUid { uid }) =>
        {
            HostReply::Entity(crate::entities::byUid(uid).map(|entity| entityInfo(&entity)))
        }

        HostCall::Entity(EntityRequest::EntitiesNear { world: dimension, pos, radius }) =>
        {
            ok(area::radius(radius).and_then(|()| world(dimension)), |world| {
                let bounds: Rc<AxisAlignedBB> = AxisAlignedBB::getBoundingBoxFromPool(
                    pos[0] - radius,
                    pos[1] - radius,
                    pos[2] - radius,
                    pos[0] + radius,
                    pos[1] + radius,
                    pos[2] + radius,
                );

                let found: Vec<Rc<Entity>> = world.getEntitiesWithinAABB("Entity", &bounds);
                HostReply::Entities(found.iter().map(entityInfo).collect())
            })
        }

        HostCall::Stored(StoredRequest::EntityData { world: dimension, id }) =>
        {
            ok(entity(dimension, id), |entity| HostReply::Bytes(crate::entities::data(&entity, runtime.id())))
        }

        HostCall::Stored(StoredRequest::SetEntityData { world: dimension, id, data }) =>
        {
            unit(entity(dimension, id).map(|entity| crate::entities::setData(&entity, runtime.id(), data)))
        }

        HostCall::Worldgen(WorldgenRequest::PlaceTemplate { world: dimension, template, origin, rotation, seed }) =>
        {
            ok(
                world(dimension).and_then(|world| {
                    crate::content::structure_templates::place(&world, &template, origin, rotation, seed)
                }),
                HostReply::Bool,
            )
        }

        // the vanilla note block path runs the event here and sends it to every client near the block
        HostCall::World(WorldRequest::BlockEvent { world: dimension, pos, kind, data }) =>
        {
            unit(world(dimension).map(|world| {
                world.playNoteAt(pos.x, pos.y, pos.z, kind, data);
            }))
        }

        HostCall::World(WorldRequest::Difficulty { world: dimension }) =>
        {
            ok(world(dimension).and_then(|world| difficulty(&world)), HostReply::Int)
        }

        HostCall::World(WorldRequest::Blocks { world: dimension, min, max }) =>
        {
            ok(world(dimension).and_then(|world| super::blocks::read(&world, min, max)), HostReply::Blocks)
        }

        HostCall::World(WorldRequest::BlocksAt { world: dimension, positions }) =>
        {
            ok(world(dimension).and_then(|world| super::blocks::readAt(&world, &positions)), HostReply::Blocks)
        }

        HostCall::World(WorldRequest::HasTile { world: dimension, pos }) => ok(world(dimension), |world| {
            HostReply::Bool(game::block::Block::isBlockContainer(world.getBlockId(pos.x, pos.y, pos.z)))
        }),

        HostCall::Stored(StoredRequest::EntityValue { world: dimension, id, key, saved }) =>
        {
            ok(entity(dimension, id), |entity| {
                HostReply::Bytes(crate::entities::value(&entity, runtime.id(), &key, saved))
            })
        }

        HostCall::Stored(StoredRequest::SetEntityValue { world: dimension, id, key, saved, kept, data }) => unit(
            entity(dimension, id)
                .map(|entity| crate::entities::setValue(&entity, runtime.id(), &key, saved, kept, data)),
        ),

        HostCall::Entity(EntityRequest::Accelerate { world: dimension, id, strafe, forward, factor }) =>
        {
            unit(entity(dimension, id).map(|entity| entity.moveFlying(strafe, forward, factor)))
        }

        HostCall::Entity(EntityRequest::Step { world: dimension, id, motion: [x, y, z] }) =>
        {
            unit(entity(dimension, id).map(|entity| entity.moveEntity(x, y, z)))
        }

        HostCall::Entity(EntityRequest::AnimateWalk { world: dimension, id }) =>
        {
            unit(entity(dimension, id).and_then(|entity| {
                living(&entity).ok_or("only living entities walk")?;
                entity_living::animateWalk(&entity);
                Ok(())
            }))
        }

        HostCall::Entity(EntityRequest::MoveEntity { world: dimension, id, pos, motion, rotation }) =>
        {
            unit(entity(dimension, id).map(|entity| {
                let [yaw, pitch] = rotation.unwrap_or([entity.m_rotationYaw.get(), entity.m_rotationPitch.get()]);

                if let Some([x, y, z]) = pos
                {
                    entity.setLocationAndAngles(x, y, z, yaw, pitch);
                }
                else if rotation.is_some()
                {
                    entity.m_rotationYaw.set(yaw);
                    entity.m_rotationPitch.set(pitch);
                }

                if let Some([x, y, z]) = motion
                {
                    entity.setVelocity(x, y, z);

                    // a player moves itself, the tracker sends it new motion only flagged as a knockback
                    if entity.instanceOf("EntityPlayer")
                    {
                        entity.setBeenAttacked();
                    }
                }
            }))
        }

        HostCall::Entity(EntityRequest::DamageEntityAs { world: dimension, id, source, amount, kind }) =>
        {
            let Some(kind) = crate::damage::kind(&kind)
            else
            {
                return HostReply::Error(format!("{kind} is not a damage type"));
            };

            ok(entity(dimension, id), |target| {
                let attacker: Option<Rc<Entity>> = source.and_then(|source| context::entityIn(dimension, source));
                HostReply::Bool(target.attackEntityFrom(&DamageSource::withAttacker(kind, attacker.as_ref()), amount))
            })
        }

        HostCall::Entity(EntityRequest::DamageType) => HostReply::Id(crate::damage::current()),

        HostCall::Inventory(InventoryRequest::InsertItem { world: dimension, pos, face, stack, simulate }) =>
        {
            ok(world(dimension), |world| match stackFrom(&stack)
            {
                Some(stack) => HostReply::Int(crate::tech::insert(&world, pos, face, &stack, simulate)),

                None => HostReply::Error("cannot insert an empty or unknown stack".to_owned()),
            })
        }

        HostCall::Inventory(InventoryRequest::ExtractItem { world: dimension, pos, face, max, simulate }) =>
        {
            ok(world(dimension), |world| {
                let taken: Option<Rc<ItemStack>> = crate::tech::extract(&world, pos, face, max, simulate);
                HostReply::Stack(taken.map(|stack| stackData(&stack)))
            })
        }

        HostCall::Inventory(InventoryRequest::ExtractMatching {
            world: dimension,
            pos,
            face,
            filter,
            max,
            simulate,
        }) => ok(world(dimension), |world| {
            let taken: Option<Rc<ItemStack>> = crate::tech::extractMatching(&world, pos, face, &filter, max, simulate);
            HostReply::Stack(taken.map(|stack| stackData(&stack)))
        }),

        HostCall::Player(PlayerRequest::UnlockAchievement { player: id, achievement }) =>
        {
            ok(player(id), |target| HostReply::Bool(crate::content::progress::unlock(&target, &achievement)))
        }

        HostCall::Player(PlayerRequest::HasAchievement { player: id, achievement }) =>
        {
            ok(player(id), |target| HostReply::Bool(game::stats::named::unlocked(&target, &achievement.to_string())))
        }

        HostCall::Player(PlayerRequest::AddStat { player: id, stat, amount }) =>
        {
            unit(player(id).map(|target| crate::content::progress::addStat(&target, &stat, amount)))
        }

        HostCall::Player(PlayerRequest::StatValue { player: id, stat }) =>
        {
            ok(player(id), |target| HostReply::Int(game::stats::named::value(&target, &stat)))
        }

        HostCall::Entity(EntityRequest::AddEffect { world: dimension, id, effect, level, ticks }) =>
        {
            unit(entity(dimension, id).and_then(|target| crate::content::effects::add(&target, &effect, level, ticks)))
        }

        HostCall::Entity(EntityRequest::RemoveEffect { world: dimension, id, effect }) =>
        {
            unit(entity(dimension, id).map(|target| crate::content::effects::remove(&target, &effect)))
        }

        HostCall::Entity(EntityRequest::EffectLevel { world: dimension, id, effect }) =>
        {
            ok(entity(dimension, id), |target| HostReply::Int(crate::content::effects::level(&target, &effect)))
        }

        HostCall::Entity(EntityRequest::SetModifier {
            world: dimension,
            id,
            attribute,
            modifier,
            amount,
            operation,
        }) => unit(
            entity(dimension, id)
                .and_then(|target| crate::attributes::set(&target, &attribute, &modifier, amount, operation)),
        ),

        HostCall::Entity(EntityRequest::AttributeValue { world: dimension, id, attribute }) => ok(
            entity(dimension, id).and_then(|target| crate::attributes::value(&target, &attribute)),
            HostReply::Double,
        ),

        HostCall::Entity(EntityRequest::RemoveModifier { world: dimension, id, attribute, modifier }) =>
        {
            unit(entity(dimension, id).and_then(|target| crate::attributes::remove(&target, &attribute, &modifier)))
        }

        HostCall::Entity(EntityRequest::KillEntity { world: dimension, id }) =>
        {
            unit(entity(dimension, id).map(|entity| entity.setEntityDead()))
        }

        HostCall::Entity(EntityRequest::MoveTowards { world: dimension, id, pos, speed }) =>
        {
            unit(entity(dimension, id).map(|entity| {
                crate::entities::moveTowards(&entity, pos, speed);
            }))
        }

        HostCall::Player(PlayerRequest::Players { world: dimension }) =>
        {
            let worlds: Vec<Rc<World>> = match dimension
            {
                Some(dimension) => context::world(dimension).into_iter().collect(),
                None => context::worlds(),
            };
            HostReply::Entities(
                worlds
                    .iter()
                    .flat_map(|world| world.m_playerEntities.toVec())
                    .map(|player| entityInfo(&player))
                    .collect(),
            )
        }

        HostCall::Player(PlayerRequest::Chat { player: target, message }) => unit(match target
        {
            Some(id) => player(id).map(|player| player.addChatMessage(&message)),

            None =>
            {
                for world in context::worlds()
                {
                    for player in world.m_playerEntities.toVec()
                    {
                        player.addChatMessage(&message);
                    }
                }

                Ok(())
            }
        }),

        HostCall::Player(PlayerRequest::Give { player: id, stack }) => unit(player(id).and_then(|player| {
            let stack: Rc<ItemStack> = stackFrom(&stack).ok_or("cannot give an empty or unknown stack")?;
            whole::give(&player, &stack);
            Ok(())
        })),

        HostCall::Inventory(InventoryRequest::GiveWhole { player: id, whole }) => unit(player(id).and_then(|player| {
            whole::give(&player, &whole::fromWhole(&whole)?);
            Ok(())
        })),

        HostCall::Inventory(InventoryRequest::TakeWhole { at, count, simulate }) =>
        {
            ok(whole::take(at, count, simulate), HostReply::Whole)
        }

        HostCall::Inventory(InventoryRequest::PutWhole { at, whole, simulate }) =>
        {
            ok(whole::put(at, &whole, simulate), HostReply::Int)
        }

        HostCall::Inventory(InventoryRequest::MoveStack { from, to, count }) =>
        {
            ok(whole::moveStack(from, to, count), HostReply::Int)
        }

        HostCall::Inventory(InventoryRequest::ExtractWhole { world: dimension, pos, face, filter, max, simulate }) =>
        {
            ok(world(dimension), |world| {
                let taken: Option<Rc<ItemStack>> = match &filter
                {
                    Some(filter) => crate::tech::extractMatching(&world, pos, face, filter, max, simulate),
                    None => crate::tech::extract(&world, pos, face, max, simulate),
                };
                match taken.map(|stack| whole::toWhole(&stack, stack.m_stackSize.get())).transpose()
                {
                    Ok(whole) => HostReply::Whole(whole),
                    Err(error) => HostReply::Error(error),
                }
            })
        }

        HostCall::Inventory(InventoryRequest::InsertWhole { world: dimension, pos, face, whole, simulate }) =>
        {
            let inserted: Result<i32, String> = world(dimension)
                .and_then(|world| Ok(crate::tech::insert(&world, pos, face, &whole::fromWhole(&whole)?, simulate)));
            ok(inserted, HostReply::Int)
        }

        HostCall::Inventory(InventoryRequest::DropWhole { world: dimension, pos, whole, motion, delay }) =>
        {
            let dropped: Result<i32, String> = world(dimension)
                .and_then(|world| crate::tech::drop(&world, pos, whole::fromWhole(&whole)?, motion, delay));
            ok(dropped, HostReply::Int)
        }

        HostCall::Stored(StoredRequest::StackComponent { at, component }) => ok(stackAt(at), |stack| {
            HostReply::Bytes(stack.m_components.borrow().get(&component.to_string()).cloned().unwrap_or_default())
        }),

        HostCall::Stored(StoredRequest::SetStackComponent { at, component, data }) =>
        {
            let owned: Result<(), String> = match at
            {
                StackRef::Hooked => Err("the hooked stack is read only".to_owned()),
                _ if component.namespace() == runtime.id() => Ok(()),
                _ => Err(format!("{component} is outside the namespace {}", runtime.id())),
            };
            unit(
                owned
                    .and_then(|()| stackAt(at))
                    .map(|stack| setAttachment(&stack.m_components, &component.to_string(), data)),
            )
        }

        HostCall::Entity(EntityRequest::ItemEntityStack { world: dimension, id }) =>
        {
            ok(entity(dimension, id), |entity| {
                let fields: Option<&game::entity::entity_item::ItemFields> = entity.m_ext.asAny().downcast_ref();
                HostReply::Stack(fields.and_then(|fields| fields.m_item.get()).map(|stack| stackData(&stack)))
            })
        }

        HostCall::Player(PlayerRequest::HeldStack { player: id }) =>
        {
            ok(player(id), |player| HostReply::Stack(heldStack(&player).map(|stack| stackData(&stack))))
        }

        HostCall::Player(PlayerRequest::SetHeldStack { player: id, stack }) => unit(player(id).map(|player| {
            let inventory: Rc<InventoryPlayer> = entity_player::inventory(&player);
            let slot: i32 = inventory.m_currentItem.get();
            inventory.setInventorySlotContents(slot, context::restack(inventory.getStackInSlot(slot), stack.as_ref()));
        })),

        HostCall::World(WorldRequest::SetSpawner { world: dimension, pos, entity }) =>
        {
            unit(world(dimension).and_then(|world| {
                world.setBlockWithNotify(pos.x, pos.y, pos.z, game::block::Block::MOB_SPAWNER);

                let tile: Rc<TileEntity> = world
                    .getBlockTileEntity(pos.x, pos.y, pos.z)
                    .ok_or_else(|| format!("no spawner tile at {pos:?}"))?;
                game::tileentity::tile_entity_mob_spawner::setMobID(
                    &tile,
                    Some(jvm::string::JString::from(spawnerKey(entity).as_str())),
                );
                Ok(())
            }))
        }

        HostCall::World(WorldRequest::RandomTick { world: dimension, pos }) => unit(world(dimension).map(|world| {
            let id: i32 = world.getBlockId(pos.x, pos.y, pos.z);
            if id != 0
                && game::block::Block::tickOnLoad(id)
                && let Some(block) = game::block::Block::byId(id)
            {
                block.updateTick(&world, pos.x, pos.y, pos.z, &world.m_rand);
            }
        })),

        HostCall::Registry(RegistryRequest::MaxDamage { item }) =>
        {
            HostReply::Int(context::itemById(item).map_or(0, |item| item.getMaxDamage()))
        }

        HostCall::Screen(ScreenRequest::SetDynamicTexture { name, width, height, pixels }) =>
        {
            let area: Option<usize> =
                (0 < width && 0 < height).then(|| (width as usize).checked_mul(height as usize)).flatten();
            let fits: bool = area == Some(pixels.len());
            if !fits
            {
                return HostReply::Error(format!("texture {name} has {} pixels for {width} by {height}", pixels.len()));
            }

            crate::textures::set(name.to_string(), width, height, pixels);
            HostReply::Unit
        }

        HostCall::Registry(RegistryRequest::BlockMapColor { block }) => HostReply::Int(
            context::blockById(block).map_or(0, |block| block.m_blockMaterial.m_materialMapColor.m_colorValue),
        ),
        HostCall::World(WorldRequest::Fertilize { world: dimension, pos }) => unit(world(dimension).map(|world| {
            // vanilla bone meal used on the block, with a throwaway item entity as the holder it never reads
            let stack: Rc<ItemStack> = ItemStack::withItemDamage(&game::item::Item::dyePowder(), 1, BONE_MEAL);
            let holder: Rc<Entity> = game::entity::entity_item::create(
                &world,
                f64::from(pos.x),
                f64::from(pos.y),
                f64::from(pos.z),
                Rc::clone(&stack),
            );
            stack.getItem().onItemUse(&stack, &holder, &world, pos.x, pos.y, pos.z, 1);
        })),

        HostCall::Player(PlayerRequest::DamageHeld { player: id, amount }) => unit(player(id).map(|player| {
            let Some(stack) = heldStack(&player)
            else
            {
                return;
            };

            stack.damageItem(amount, &player);

            if stack.m_stackSize.get() <= 0
            {
                entity_player::destroyCurrentEquippedItem(&player);
            }
        })),

        HostCall::World(WorldRequest::PlaySound { world: dimension, pos, sound, volume, pitch }) =>
        {
            unit(world(dimension).map(|world| {
                world.playSoundEffect(pos[0], pos[1], pos[2], &sound, volume, pitch);

                let message: Sound = loader::Sound { world: dimension, pos, sound, volume, pitch };
                loader::broadcastNear(loader::SOUND, &world, pos, &message);
            }))
        }

        HostCall::World(WorldRequest::Particle { world: dimension, name, pos, motion }) =>
        {
            unit(world(dimension).map(|world| {
                if !crate::netplay::hidesParticle(pos)
                {
                    world.spawnParticle(&name, pos[0], pos[1], pos[2], motion[0], motion[1], motion[2]);
                }

                let message: Particle = loader::Particle { world: dimension, name, pos, motion };
                loader::broadcastNear(loader::PARTICLE, &world, pos, &message);
            }))
        }

        HostCall::World(WorldRequest::CheckLeafDecay { world: dimension, pos }) => ok(
            world(dimension).map(|world| game::block::block_leaves::beginDecay(&world, pos.x, pos.y, pos.z)),
            HostReply::Bool,
        ),

        HostCall::World(WorldRequest::Lightning { world: dimension, pos }) => unit(world(dimension).map(|world| {
            world.addWeatherEffect(game::entity::entity_lightning_bolt::create(&world, pos[0], pos[1], pos[2]));
        })),

        HostCall::Inventory(InventoryRequest::InventorySlot { player: id, slot }) => ok(player(id), |player| {
            HostReply::Stack(context::stackIn(&*entity_player::inventory(&player), slot).map(|stack| stackData(&stack)))
        }),

        HostCall::Inventory(InventoryRequest::SetInventorySlot { player: id, slot, stack }) =>
        {
            // a new stack object makes the held item replay its equip animation so the same item is changed in place
            unit(
                player(id)
                    .and_then(|player| context::setStackIn(&*entity_player::inventory(&player), slot, stack.as_ref())),
            )
        }

        HostCall::Inventory(InventoryRequest::CursorStack { player: id }) => ok(player(id), |player| {
            HostReply::Stack(entity_player::inventory(&player).getItemStack().map(|stack| stackData(&stack)))
        }),

        HostCall::Inventory(InventoryRequest::SetCursorStack { player: id, stack }) => unit(player(id).map(|player| {
            let inventory: Rc<InventoryPlayer> = entity_player::inventory(&player);
            inventory.setItemStack(context::restack(inventory.getItemStack(), stack.as_ref()));
            crate::netplay::syncCursor(&player);
        })),
        HostCall::Screen(ScreenRequest::TextWidth { text }) => HostReply::Int(crate::netplay::textWidth(&text)),

        HostCall::World(WorldRequest::SetWorldTime { time }) =>
        {
            context::worlds().iter().for_each(|world| world.setWorldTime(time));
            HostReply::Unit
        }

        HostCall::World(WorldRequest::SetSkyTime { world: dimension, time }) =>
        {
            crate::worlds::setSkyTime(dimension, time);
            HostReply::Unit
        }

        HostCall::Player(PlayerRequest::IsOp { player: id }) =>
        {
            ok(player(id), |player| HostReply::Bool(crate::netplay::isOp(&player)))
        }
        HostCall::Inventory(InventoryRequest::OpenSlot { player: id, slot }) => ok(player(id), |player| {
            let open: Option<Rc<Container>> = entity_player::fields(&player).m_craftingInventory.get();
            let stack: Option<Rc<ItemStack>> = open
                .filter(|container| slot >= 0 && slot < container.m_slots.size())
                .and_then(|container| container.m_slots.get(slot).getStack());
            HostReply::Stack(stack.map(|stack| stackData(&stack)))
        }),

        HostCall::Inventory(InventoryRequest::OpenGrid { player: id }) => ok(player(id), |player| {
            let side: i32 = whole::grid(&player).map_or(0, |grid| grid.getSizeInventory().isqrt());
            HostReply::Size(side, side)
        }),
        HostCall::Inventory(InventoryRequest::GridSlot { player, slot }) =>
        {
            ok(whole::Place::at(StackRef::Grid { player, slot }), |place| {
                HostReply::Stack(place.get().map(|stack| stackData(&stack)))
            })
        }

        HostCall::Registry(RegistryRequest::DisplayName { stack }) =>
        {
            HostReply::Text(stackFrom(&stack).map(|stack| crate::viewer::displayName(&stack)).unwrap_or_default())
        }

        HostCall::World(WorldRequest::Explode { world: dimension, pos, power }) =>
        {
            unit(area::power(power).and_then(|()| world(dimension)).map(|world| {
                world.createExplosion(None, pos[0], pos[1], pos[2], power);
            }))
        }
        call @ (HostCall::Registry(RegistryRequest::ExplosionResistance { .. })
        | HostCall::World(WorldRequest::BlastBlock { .. })
        | HostCall::World(WorldRequest::BlockDensity { .. })
        | HostCall::World(WorldRequest::ExplodeWith { .. })) => crate::blast::handle(call),

        other => crate::tech::handle(runtime, other),
    }
}
