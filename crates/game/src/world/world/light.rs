use super::LIGHTING_UPDATES_SCHEDULED;
use crate::block::Block;
use crate::world::{Chunk, EnumSkyBlock, MetadataChunkBlock, World};
use jvm::warning;
use std::rc::Rc;

fn outside(x: i32, z: i32) -> bool { x < -32000000 || z < -32000000 || x >= 32000000 || z > 32000000 }

// one cell's light reads with its own chunk looked up once since reads load and unload no chunks
pub(crate) struct LightReader<'a>
{
    m_world: &'a World,
    m_chunk: Option<Rc<Chunk>>,
    m_chunkX: i32,
    m_chunkZ: i32,
}

impl<'a> LightReader<'a>
{
    pub(crate) fn new(world: &'a World, x: i32, z: i32) -> Self
    {
        Self { m_world: world, m_chunk: world.loadedChunk(x >> 4, z >> 4), m_chunkX: x >> 4, m_chunkZ: z >> 4 }
    }

    // blockExists for a cell in the reader's own chunk
    pub(crate) fn loaded(&self, y: i32) -> bool { self.m_chunk.is_some() && y >= 0 && y < self.m_world.height() }

    fn local(&self, x: i32, y: i32, z: i32) -> Option<&Rc<Chunk>>
    {
        let inside: bool = x >> 4 == self.m_chunkX && z >> 4 == self.m_chunkZ && !outside(x, z);
        if !inside || y < 0 || y >= self.m_world.height()
        {
            return None;
        }

        self.m_chunk.as_ref()
    }

    pub(crate) fn chunk(&self) -> Option<&Rc<Chunk>> { self.m_chunk.as_ref() }

    pub(crate) fn savedLight(&self, kind: EnumSkyBlock, x: i32, y: i32, z: i32) -> i32
    {
        match self.local(x, y, z)
        {
            Some(chunk) => chunk.getSavedLightValue(kind, x & 15, y, z & 15),
            None => self.m_world.getSavedLightValue(kind, x, y, z),
        }
    }

    pub(crate) fn blockId(&self, x: i32, y: i32, z: i32) -> i32
    {
        match self.local(x, y, z)
        {
            Some(chunk) => chunk.getBlockID(x & 15, y, z & 15),
            None => self.m_world.getBlockId(x, y, z),
        }
    }

    pub(crate) fn seesSky(&self, x: i32, y: i32, z: i32) -> bool
    {
        match self.local(x, y, z)
        {
            Some(chunk) => chunk.canBlockSeeTheSky(x & 15, y, z & 15),
            None => self.m_world.canExistingBlockSeeTheSky(x, y, z),
        }
    }
}

impl World
{
    pub fn canBlockSeeTheSky(&self, x: i32, y: i32, z: i32) -> bool
    {
        self.getChunkFromChunkCoords(x >> 4, z >> 4).canBlockSeeTheSky(x & 15, y, z & 15)
    }

    pub fn getFullBlockLightValue(&self, x: i32, y: i32, z: i32) -> i32
    {
        if y < 0
        {
            return 0;
        }

        let y: i32 = y.min(self.height() - 1);
        self.getChunkFromChunkCoords(x >> 4, z >> 4).getBlockLightValue(x & 15, y, z & 15, 0)
    }

    pub fn getBlockLightValue(&self, x: i32, y: i32, z: i32) -> i32 { self.getBlockLightValue_do(x, y, z, true) }

    pub fn getBlockLightValue_do(&self, x: i32, y: i32, z: i32, useNeighborLight: bool) -> i32
    {
        if outside(x, z)
        {
            return 15;
        }

        if useNeighborLight
        {
            let blockId: i32 = self.getBlockId(x, y, z);
            if blockId == Block::STAIR_SINGLE
                || blockId == Block::TILLED_FIELD
                || blockId == Block::STAIR_COMPACT_COBBLESTONE
                || blockId == Block::STAIR_COMPACT_PLANKS
            {
                let mut value: i32 = self.getBlockLightValue_do(x, y + 1, z, false);
                let value2: i32 = self.getBlockLightValue_do(x + 1, y, z, false);
                let value3: i32 = self.getBlockLightValue_do(x - 1, y, z, false);
                let value4: i32 = self.getBlockLightValue_do(x, y, z + 1, false);
                let value5: i32 = self.getBlockLightValue_do(x, y, z - 1, false);

                if value2 > value
                {
                    value = value2;
                }

                if value3 > value
                {
                    value = value3;
                }

                if value4 > value
                {
                    value = value4;
                }

                if value5 > value
                {
                    value = value5;
                }

                return value;
            }
        }

        if y < 0
        {
            return 0;
        }

        let y: i32 = y.min(self.height() - 1);
        let chunk: Rc<Chunk> = self.getChunkFromChunkCoords(x >> 4, z >> 4);
        chunk.getBlockLightValue(x & 0xF, y, z & 0xF, self.m_skylightSubtracted.get())
    }

    pub fn canExistingBlockSeeTheSky(&self, x: i32, y: i32, z: i32) -> bool
    {
        if outside(x, z) || y < 0
        {
            return false;
        }
        if y >= self.height()
        {
            return true;
        }

        match self.loadedChunk(x >> 4, z >> 4)
        {
            Some(chunk) => chunk.canBlockSeeTheSky(x & 15, y, z & 15),
            None => false,
        }
    }

    pub fn getHeightValue(&self, x: i32, z: i32) -> i32
    {
        if outside(x, z) || !self.chunkExists(x >> 4, z >> 4)
        {
            return 0;
        }

        self.getChunkFromChunkCoords(x >> 4, z >> 4).getHeightValue(x & 15, z & 15)
    }

    pub fn neighborLightPropagationChanged(&self, kind: EnumSkyBlock, x: i32, y: i32, z: i32, light: i32)
    {
        let mut light: i32 = light;

        if self.worldProvider().m_hasNoSky.get() && kind == EnumSkyBlock::Sky
        {
            return;
        }
        let reader: LightReader = LightReader::new(self, x, z);
        if !reader.loaded(y)
        {
            return;
        }

        if kind == EnumSkyBlock::Sky
        {
            if reader.seesSky(x, y, z)
            {
                light = 15;
            }
        }
        else if kind == EnumSkyBlock::Block
        {
            let blockId: i32 = reader.blockId(x, y, z);
            if Block::lightValue(blockId) > light
            {
                light = Block::lightValue(blockId);
            }
        }

        if reader.savedLight(kind, x, y, z) != light
        {
            self.scheduleLightingUpdate(kind, x, y, z, x, y, z);
        }
    }

    pub fn getSavedLightValue(&self, kind: EnumSkyBlock, x: i32, y: i32, z: i32) -> i32
    {
        let mut y: i32 = y;
        if y < 0
        {
            y = 0;
        }

        if y >= self.height()
        {
            y = self.height() - 1;
        }

        if y >= 0 && y < self.height() && !outside(x, z)
        {
            return match self.loadedChunk(x >> 4, z >> 4)
            {
                Some(chunk) => chunk.getSavedLightValue(kind, x & 15, y, z & 15),
                None => 0,
            };
        }

        kind.defaultValue()
    }

    pub fn setLightValue(&self, kind: EnumSkyBlock, x: i32, y: i32, z: i32, light: i32)
    {
        if outside(x, z) || y < 0 || y >= self.height()
        {
            return;
        }

        let Some(chunk) = self.loadedChunk(x >> 4, z >> 4)
        else
        {
            return;
        };

        chunk.setLightValue(kind, x & 15, y, z & 15, light);
        self.lightChanged(x, y, z);
    }

    pub(crate) fn lightChanged(&self, x: i32, y: i32, z: i32)
    {
        let mut i: i32 = 0;
        while i < self.m_worldAccesses.size()
        {
            self.m_worldAccesses.get(i).markBlockAndNeighborsNeedsUpdate(x, y, z);
            i += 1;
        }
    }

    pub fn getBrightness(&self, x: i32, y: i32, z: i32, blockLight: i32) -> f32
    {
        let mut i: i32 = self.getBlockLightValue(x, y, z);
        if i < blockLight
        {
            i = blockLight;
        }

        self.worldProvider().brightness(i)
    }

    pub fn getLightBrightness(&self, x: i32, y: i32, z: i32) -> f32
    {
        self.worldProvider().brightness(self.getBlockLightValue(x, y, z))
    }

    pub fn isDaytime(&self) -> bool { self.m_skylightSubtracted.get() < 4 }

    pub fn updatingLighting(&self) -> bool
    {
        if self.m_lightingUpdatesCounter.get() >= 50
        {
            return false;
        }

        self.m_lightingUpdatesCounter.set(self.m_lightingUpdatesCounter.get() + 1);

        let result: Result<bool, jvm::throwable::Throwable> =
            jvm::throwable::catchThrowable(&jvm::throwable::THROWABLE, || {
                let mut i: i32 = 500;

                while self.m_lightingToUpdate.size() > 0
                {
                    i -= 1;
                    if i <= 0
                    {
                        return true;
                    }

                    let last: Rc<MetadataChunkBlock> =
                        self.m_lightingToUpdate.removeAt(self.m_lightingToUpdate.size() - 1);
                    last.run(self);
                }

                false
            });
        self.m_lightingUpdatesCounter.set(self.m_lightingUpdatesCounter.get() - 1);

        match result
        {
            Ok(value) => value,
            Err(throwable) => jvm::throwable::rethrow(throwable),
        }
    }

    pub fn scheduleLightingUpdate(
        &self,
        kind: EnumSkyBlock,
        minX: i32,
        minY: i32,
        minZ: i32,
        maxX: i32,
        maxY: i32,
        maxZ: i32,
    )
    {
        self.scheduleLightingUpdate_do(kind, minX, minY, minZ, maxX, maxY, maxZ, true);
    }

    pub fn scheduleLightingUpdate_do(
        &self,
        kind: EnumSkyBlock,
        minX: i32,
        minY: i32,
        minZ: i32,
        maxX: i32,
        maxY: i32,
        maxZ: i32,
        expand: bool,
    )
    {
        if self.worldProvider().m_hasNoSky.get() && kind == EnumSkyBlock::Sky
        {
            return;
        }

        if kind == EnumSkyBlock::Sky && self.batched(minX, minY, minZ, maxX, maxY, maxZ)
        {
            return;
        }

        LIGHTING_UPDATES_SCHEDULED.with(|count| count.set(count.get() + 1));

        let result: Result<(), jvm::throwable::Throwable> =
            jvm::throwable::catchThrowable(&jvm::throwable::THROWABLE, || {
                if LIGHTING_UPDATES_SCHEDULED.with(|count| count.get()) == 50
                {
                    return;
                }

                let i: i32 = (maxX + minX) / 2;
                let j: i32 = (maxZ + minZ) / 2;
                let reader: LightReader = LightReader::new(self, i, j);
                let column: Option<&Rc<Chunk>> = reader.chunk().filter(|_| reader.loaded(64));
                if column.is_none_or(|chunk| chunk.isEmpty())
                {
                    return;
                }

                let k: i32 = self.m_lightingToUpdate.size();

                if expand
                {
                    let mut l: i32 = 5;
                    if l > k
                    {
                        l = k;
                    }

                    for i1 in 0..l
                    {
                        let block: Rc<MetadataChunkBlock> =
                            self.m_lightingToUpdate.get(self.m_lightingToUpdate.size() - i1 - 1);

                        if block.m_type == kind && block.expand(minX, minY, minZ, maxX, maxY, maxZ)
                        {
                            return;
                        }
                    }
                }

                self.m_lightingToUpdate.add(Rc::new(MetadataChunkBlock::new(kind, minX, minY, minZ, maxX, maxY, maxZ)));

                let j1: i32 = 1000000;

                if self.m_lightingToUpdate.size() > 1000000
                {
                    warning!("More than {j1} updates, aborting lighting updates");
                    self.m_lightingToUpdate.clear();
                }
            });
        LIGHTING_UPDATES_SCHEDULED.with(|count| count.set(count.get() - 1));

        if let Err(throwable) = result
        {
            jvm::throwable::rethrow(throwable);
        }
    }

    pub fn calculateInitialSkylight(&self)
    {
        let i: i32 = self.calculateSkylightSubtracted(1.0);
        if i != self.m_skylightSubtracted.get()
        {
            self.m_skylightSubtracted.set(i);
        }
    }
}
