use common::nbt::NBTTagCompound;

const BYTE_IDS: i32 = 256;
const WIDE: &str = "Id";

// vanilla saves keep their one byte tag
pub fn write(nbt: &NBTTagCompound, key: &str, block: i32)
{
    nbt.setByte(key, block as i8);

    if block >= BYTE_IDS
    {
        nbt.setShort(&format!("{key}{WIDE}"), block as i16);
    }
}

pub fn read(nbt: &NBTTagCompound, key: &str) -> i32
{
    let wide: String = format!("{key}{WIDE}");
    if nbt.hasKey(&wide)
    {
        i32::from(nbt.getShort(&wide))
    }
    else
    {
        i32::from(nbt.getByte(key) as u8)
    }
}
