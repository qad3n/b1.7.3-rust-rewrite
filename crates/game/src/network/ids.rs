use jvm::io::{DataInputStream, DataOutputStream, InputStream, IoResult, OutputStream};

// rewrite: beta sends an item id as a short and a dimension as a byte, a mod id that does not fit follows the
// highest value of that width as an int
const ITEM_ESCAPE: i16 = i16::MAX;
const DIMENSION_ESCAPE: i8 = i8::MAX;

pub fn writeItem<S: OutputStream>(output: &mut DataOutputStream<S>, id: i32) -> IoResult<()>
{
    if id < ITEM_ESCAPE as i32
    {
        return output.writeShort(id);
    }

    output.writeShort(ITEM_ESCAPE as i32)?;
    output.writeInt(id)
}

pub fn readItem<S: InputStream>(input: &mut DataInputStream<S>) -> IoResult<i32>
{
    let short: i16 = input.readShort()?;
    if short != ITEM_ESCAPE
    {
        return Ok(short as i32);
    }

    input.readInt()
}

pub fn writeDimension<S: OutputStream>(output: &mut DataOutputStream<S>, id: i32) -> IoResult<()>
{
    if (i8::MIN as i32..DIMENSION_ESCAPE as i32).contains(&id)
    {
        return output.writeByte(id);
    }

    output.writeByte(DIMENSION_ESCAPE as i32)?;
    output.writeInt(id)
}

pub fn readDimension<S: InputStream>(input: &mut DataInputStream<S>) -> IoResult<i32>
{
    let byte: i8 = input.readByte()?;
    if byte != DIMENSION_ESCAPE
    {
        return Ok(byte as i32);
    }

    input.readInt()
}
