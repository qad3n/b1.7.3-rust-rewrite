use jvm::io::ByteArrayInputStream;
use std::path::PathBuf;

pub fn assetRoot() -> PathBuf { jvm::data_dir::assets() }

pub fn getResourceAsStream(path: &str) -> Option<ByteArrayInputStream>
{
    crate::resources::readBeta(path).map(ByteArrayInputStream::new)
}
