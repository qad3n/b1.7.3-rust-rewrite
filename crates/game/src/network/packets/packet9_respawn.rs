use crate::network::ids;
use crate::network::net_handler::NetHandler;
use crate::network::packet::{Packet, PacketBase, PacketInput, PacketOutput};
use jvm::io::IoResult;

#[derive(Clone, Default)]
pub struct Packet9Respawn
{
    m_base: PacketBase,
    pub m_dimension: i32,
}

impl Packet9Respawn
{
    pub fn new(dimensionId: i32) -> Self { Self { m_dimension: dimensionId, ..Self::default() } }
}

impl Packet for Packet9Respawn
{
    fn base(&self) -> &PacketBase { &self.m_base }

    fn readPacketData(&mut self, input: &mut PacketInput) -> IoResult<()>
    {
        self.m_dimension = ids::readDimension(input)?;
        Ok(())
    }

    fn writePacketData(&self, output: &mut PacketOutput) -> IoResult<()>
    {
        ids::writeDimension(output, self.m_dimension)
    }

    fn processPacket(&self, handler: &dyn NetHandler) { handler.handlePlayerRespawn(self); }

    fn getPacketSize(&self) -> i32 { 1 }
}
