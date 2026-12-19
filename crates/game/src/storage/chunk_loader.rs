use crate::entity::{Entity, EntityList};
// java.io.File calls are port stand-ins
use crate::port::file;
use crate::tileentity::TileEntity;
use crate::world::{Chunk, High, IChunkLoader, World, WorldInfo};
use common::nbt::{CompressedStreamTools, NBTBase, NBTTagCompound, NBTTagList};
use common::world::NibbleArray;
use jvm::io::{FileInputStream, FileOutputStream, IoResult};
use jvm::throwable::{self, OrNpe, Throwable};
use jvm::{trace, warning};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const HEIGHT_MAP_SIZE: usize = 256;
// rewrite: a column of a dimension taller than a byte can count saves its height map as two big endian bytes
const WIDE_HEIGHT_MAP_SIZE: usize = HEIGHT_MAP_SIZE * 2;
const BYTE_MASK: i32 = 0xFF;
const FOLDER_MASK: i32 = 63;
const ADD: &str = "Add";
// rewrite: block id bits above the low byte as two big endian bytes a cell, written once an id passes 4095
const ADD_WIDE: &str = "AddWide";

// half bytes a cell takes in a saved array
mod width
{
    pub const NIBBLE: usize = 1;
    pub const BYTE: usize = 2;
    pub const WIDE: usize = 4;
}

pub struct ChunkLoader
{
    m_saveDir: PathBuf,
    m_createIfNecessary: bool,
}

pub(crate) fn catchException<R>(body: impl FnOnce() -> IoResult<R>) -> Option<R>
{
    let result: Result<IoResult<R>, Throwable> = throwable::catchThrowable(&throwable::EXCEPTION, body);
    match result.and_then(|inner| inner)
    {
        Ok(value) => Some(value),

        Err(error) =>
        {
            error.printStackTrace();
            None
        }
    }
}

// a byte per column at the vanilla height, as McRegion stores it, two once a column can reach past 255
fn heightBytes(chunk: &Chunk) -> Vec<i8>
{
    let heights: Vec<i16> = chunk.m_heightMap.get();

    if chunk.height() <= crate::world::HEIGHT
    {
        return heights.iter().map(|height| *height as i8).collect();
    }

    heights.iter().flat_map(|height| height.to_be_bytes()).map(|byte| byte as i8).collect()
}

fn readHeights(bytes: &[i8]) -> Option<Vec<i16>>
{
    match bytes.len()
    {
        HEIGHT_MAP_SIZE => Some(bytes.iter().map(|byte| (*byte as i32 & BYTE_MASK) as i16).collect()),

        WIDE_HEIGHT_MAP_SIZE =>
        {
            Some(bytes.chunks(2).map(|pair| i16::from_be_bytes([pair[0] as u8, pair[1] as u8])).collect())
        }

        _ => None,
    }
}

fn nibbles(chunk: &Chunk, nbt: &NBTTagCompound, key: &str) -> Vec<i8>
{
    refit(chunk, (*nbt.getByteArray(key).orNpe()).clone(), width::NIBBLE)
}

// a dimension whose height changed since the save keeps each column's bottom, a cell is width half bytes
fn refit(chunk: &Chunk, data: Vec<i8>, width: usize) -> Vec<i8>
{
    let columns: usize = crate::world::COLUMNS as usize;
    let wanted: usize = chunk.volume() as usize * width / width::BYTE;
    if data.len() == wanted || !data.len().is_multiple_of(columns)
    {
        return data;
    }

    warning!(
        "Chunk {},{} was saved {} high, refitting to {}",
        chunk.m_xPosition,
        chunk.m_zPosition,
        data.len() * width::BYTE / width / columns,
        chunk.height()
    );

    let (from, to): (usize, usize) = (data.len() / columns, wanted / columns);
    let mut fitted: Vec<i8> = vec![0; wanted];

    for column in 0..columns
    {
        let len: usize = from.min(to);
        fitted[column * to..column * to + len].copy_from_slice(&data[column * from..column * from + len]);
    }

    fitted
}

fn wideBytes(cells: &[u16]) -> Vec<i8>
{
    cells.iter().flat_map(|cell| cell.to_be_bytes()).map(|byte| byte as i8).collect()
}

fn wideCells(bytes: &[i8]) -> Vec<u16>
{
    bytes.chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0] as u8, pair[1] as u8])).collect()
}

impl ChunkLoader
{
    pub fn new(dir: &Path, make: bool) -> Self { Self { m_saveDir: dir.to_path_buf(), m_createIfNecessary: make } }

    fn chunkFileForXZ(&self, chunkX: i32, chunkZ: i32) -> Option<PathBuf>
    {
        let s: String = format!("c.{}.{}.dat", file::toStringRadix36(chunkX), file::toStringRadix36(chunkZ));
        let s1: String = file::toStringRadix36(chunkX & FOLDER_MASK);
        let s2: String = file::toStringRadix36(chunkZ & FOLDER_MASK);
        let mut file1: PathBuf = self.m_saveDir.join(s1);
        if !file::exists(&file1)
        {
            if !self.m_createIfNecessary
            {
                return None;
            }

            file::mkdir(&file1);
        }

        file1 = file1.join(s2);
        if !file::exists(&file1)
        {
            if !self.m_createIfNecessary
            {
                return None;
            }

            file::mkdir(&file1);
        }

        file1 = file1.join(s);
        if !file::exists(&file1) && !self.m_createIfNecessary
        {
            None
        }
        else
        {
            Some(file1)
        }
    }

    pub fn storeChunkInCompound(chunk: &Rc<Chunk>, world: &Rc<World>, nbt: &NBTTagCompound)
    {
        world.checkSessionLock();
        nbt.setInteger("xPos", chunk.m_xPosition);
        nbt.setInteger("zPos", chunk.m_zPosition);
        nbt.setLong("LastUpdate", world.getWorldTime());

        // rewrite: with mods loaded blocks save by name in palette sections, see block_palette
        if crate::hooks::savesBlockNames()
        {
            super::block_palette::write(chunk, nbt);
        }
        else
        {
            nbt.setByteArray("Blocks", Rc::new(chunk.m_blocks.get()));

            // block ids store their bits above the low byte under Add or AddWide, which vanilla readers ignore
            match chunk.m_high.get()
            {
                High::Empty =>
                {}
                High::Narrow(add) => nbt.setByteArray(ADD, Rc::new(add.iter().map(|byte| *byte as i8).collect())),
                High::Wide(add) => nbt.setByteArray(ADD_WIDE, Rc::new(wideBytes(&add))),
            }

            nbt.setByteArray("Data", Rc::new(chunk.data().m_data.get()));
        }
        nbt.setByteArray("SkyLight", Rc::new(chunk.skylight().m_data.get()));
        nbt.setByteArray("BlockLight", Rc::new(chunk.blocklight().m_data.get()));
        nbt.setByteArray("HeightMap", Rc::new(heightBytes(chunk)));
        nbt.setBoolean("TerrainPopulated", chunk.m_isTerrainPopulated.get());
        chunk.m_hasEntities.set(false);

        let nbttaglist: Rc<NBTBase> = NBTTagList::create();

        for slice in &chunk.m_entities
        {
            for entity in slice.toVec()
            {
                chunk.m_hasEntities.set(true);

                let nbttagcompound: Rc<NBTBase> = NBTTagCompound::create();
                if entity.addEntityID(nbttagcompound.compound())
                {
                    nbttaglist.list().setTag(nbttagcompound);
                }
            }
        }

        nbt.setTag("Entities", &nbttaglist);

        let nbttaglist1: Rc<NBTBase> = NBTTagList::create();
        let tileEntities: Vec<Rc<TileEntity>> = chunk.m_chunkTileEntityMap.with(|map| map.values());
        for tileentity in tileEntities
        {
            let nbttagcompound1: Rc<NBTBase> = NBTTagCompound::create();
            tileentity.writeToNBT(nbttagcompound1.compound());
            nbttaglist1.list().setTag(nbttagcompound1);
        }

        nbt.setTag("TileEntities", &nbttaglist1);
        // rewrite: per mod chunk data, absent unless a mod stored some
        common::nbt::attachments::write(&chunk.m_attachments.borrow(), nbt);
        trace!(
            "Chunk {},{} stored: {} entities, {} tile entities, populated {}",
            chunk.m_xPosition,
            chunk.m_zPosition,
            nbttaglist.list().tagCount(),
            nbttaglist1.list().tagCount(),
            chunk.m_isTerrainPopulated.get()
        );
    }

    pub fn loadChunkIntoWorldFromCompound(world: &Rc<World>, nbt: &NBTTagCompound) -> Rc<Chunk>
    {
        let i: i32 = nbt.getInteger("xPos");
        let j: i32 = nbt.getInteger("zPos");
        let chunk: Rc<Chunk> = Chunk::new(world, i, j);

        // rewrite: palette sections from a modded save, read even with no mods by their saved ids
        if super::block_palette::present(nbt)
        {
            super::block_palette::read(&chunk, nbt);
        }
        else
        {
            chunk.m_blocks.set(refit(&chunk, (*nbt.getByteArray("Blocks").orNpe()).clone(), width::BYTE));

            // a missing byte array reads as an empty one so the key is checked first
            if nbt.hasKey(ADD_WIDE)
            {
                let add: Vec<i8> = refit(&chunk, (*nbt.getByteArray(ADD_WIDE).orNpe()).clone(), width::WIDE);
                chunk.m_high.set(High::Wide(wideCells(&add)));
            }
            else if nbt.hasKey(ADD)
            {
                let add: Vec<i8> = refit(&chunk, (*nbt.getByteArray(ADD).orNpe()).clone(), width::NIBBLE);
                chunk.m_high.set(High::Narrow(add.iter().map(|byte| *byte as u8).collect()));
            }

            chunk.m_data.set(Some(Rc::new(NibbleArray::withData(nibbles(&chunk, nbt, "Data")))));
        }
        chunk.m_skylightMap.set(Some(Rc::new(NibbleArray::withData(nibbles(&chunk, nbt, "SkyLight")))));
        chunk.m_blocklightMap.set(Some(Rc::new(NibbleArray::withData(nibbles(&chunk, nbt, "BlockLight")))));

        let fits: bool = nbt.getByteArray("SkyLight").is_some_and(|light| light.len() * 2 == chunk.volume() as usize);
        let heightMap: Option<Vec<i16>> =
            nbt.getByteArray("HeightMap").and_then(|bytes| readHeights(&bytes)).filter(|_| fits);

        if let Some(heightMap) = &heightMap
        {
            chunk.m_heightMap.set(heightMap.clone());
        }

        chunk.m_isTerrainPopulated.set(nbt.getBoolean("TerrainPopulated"));

        let blockCount: i32 = chunk.m_blocks.with(Vec::len) as i32;

        if !chunk.data().isValid()
        {
            chunk.m_data.set(Some(Rc::new(NibbleArray::new(blockCount))));
        }

        if heightMap.is_none() || !chunk.skylight().isValid()
        {
            chunk.m_heightMap.set(vec![0; HEIGHT_MAP_SIZE]);
            chunk.m_skylightMap.set(Some(Rc::new(NibbleArray::new(blockCount))));
            chunk.populateHeightMap();
        }

        if !chunk.blocklight().isValid()
        {
            chunk.m_blocklightMap.set(Some(Rc::new(NibbleArray::new(blockCount))));
            chunk.populateLight();
        }

        let nbttaglist: Rc<NBTBase> = nbt.getTagList("Entities");
        for k in 0..nbttaglist.list().tagCount()
        {
            let nbttagcompound: Rc<NBTBase> = nbttaglist.list().tagAt(k);
            let entity: Option<Rc<Entity>> = EntityList::createEntityFromNBT(nbttagcompound.compound(), world);

            chunk.m_hasEntities.set(true);

            if let Some(entity) = entity
            {
                chunk.addEntity(&entity);
            }
        }

        let nbttaglist1: Rc<NBTBase> = nbt.getTagList("TileEntities");
        for l in 0..nbttaglist1.list().tagCount()
        {
            let nbttagcompound1: Rc<NBTBase> = nbttaglist1.list().tagAt(l);
            if let Some(tileentity) = TileEntity::createAndLoadEntity(nbttagcompound1.compound())
            {
                chunk.addTileEntity(&tileentity);
            }
        }
        // rewrite: per mod chunk data, absent unless a mod stored some
        *chunk.m_attachments.borrow_mut() = common::nbt::attachments::read(nbt);
        trace!(
            "Chunk {i},{j} read: {} entities, {} tile entities, populated {}, last update {}",
            nbttaglist.list().tagCount(),
            nbttaglist1.list().tagCount(),
            chunk.m_isTerrainPopulated.get(),
            nbt.getLong("LastUpdate")
        );
        chunk
    }

    pub(crate) fn checkChunk(world: &Rc<World>, nbt: &Rc<NBTBase>, chunkX: i32, chunkZ: i32) -> Option<Rc<Chunk>>
    {
        let compound: &NBTTagCompound = nbt.compound();
        if !compound.hasKey("Level")
        {
            warning!("Chunk file at {chunkX},{chunkZ} is missing level data, skipping");
            return None;
        }

        let level: Rc<NBTBase> = compound.getCompoundTag("Level");
        if !level.compound().hasKey("Blocks") && !super::block_palette::present(level.compound())
        {
            warning!("Chunk file at {chunkX},{chunkZ} is missing block data, skipping");
            return None;
        }

        let mut chunk: Rc<Chunk> =
            Self::loadChunkIntoWorldFromCompound(world, compound.getCompoundTag("Level").compound());

        if !chunk.isAtLocation(chunkX, chunkZ)
        {
            warning!(
                "Chunk file at {chunkX},{chunkZ} is in the wrong location; relocating. (Expected {chunkX}, {chunkZ}, got {}, {})",
                chunk.m_xPosition,
                chunk.m_zPosition
            );
            compound.setInteger("xPos", chunkX);
            compound.setInteger("zPos", chunkZ);
            chunk = Self::loadChunkIntoWorldFromCompound(world, compound.getCompoundTag("Level").compound());
        }

        chunk.fill();
        Some(chunk)
    }
}

impl IChunkLoader for ChunkLoader
{
    fn loadChunk(&self, world: &Rc<World>, chunkX: i32, chunkZ: i32) -> IoResult<Option<Rc<Chunk>>>
    {
        let Some(file1) = self.chunkFileForXZ(chunkX, chunkZ)
        else
        {
            return Ok(None);
        };
        if !file::exists(&file1)
        {
            return Ok(None);
        }

        let chunk: Option<Option<Rc<Chunk>>> = catchException(|| {
            let nbttagcompound: Rc<NBTBase> = CompressedStreamTools::readCompressed(FileInputStream::open(&file1)?)?;
            Ok(Self::checkChunk(world, &nbttagcompound, chunkX, chunkZ))
        });
        Ok(chunk.flatten())
    }

    fn saveChunk(&self, world: &Rc<World>, chunk: &Rc<Chunk>) -> IoResult<()>
    {
        world.checkSessionLock();

        let file1: PathBuf = self.chunkFileForXZ(chunk.m_xPosition, chunk.m_zPosition).orNpe();
        if file::exists(&file1)
        {
            let worldinfo: Rc<WorldInfo> = world.getWorldInfo();
            worldinfo.setSizeOnDisk(worldinfo.getSizeOnDisk() - file::length(&file1));
        }

        catchException(|| {
            let file2: PathBuf = self.m_saveDir.join("tmp_chunk.dat");
            let fileoutputstream: FileOutputStream = FileOutputStream::create(&file2, false)?;
            let nbttagcompound: Rc<NBTBase> = NBTTagCompound::create();
            let nbttagcompound1: Rc<NBTBase> = NBTTagCompound::create();
            nbttagcompound.compound().setTag("Level", &nbttagcompound1);
            Self::storeChunkInCompound(chunk, world, nbttagcompound1.compound());
            CompressedStreamTools::writeGzippedCompoundToOutputStream(&nbttagcompound, fileoutputstream)?;

            if file::exists(&file1)
            {
                file::delete(&file1);
            }

            file::renameTo(&file2, &file1);

            let worldinfo1: Rc<WorldInfo> = world.getWorldInfo();
            worldinfo1.setSizeOnDisk(worldinfo1.getSizeOnDisk() + file::length(&file1));
            Ok(())
        });

        Ok(())
    }

    fn saveExtraChunkData(&self, _world: &Rc<World>, _chunk: &Rc<Chunk>) -> IoResult<()> { Ok(()) }

    fn tick(&self) {}

    fn saveExtraData(&self) {}
}
