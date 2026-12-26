use crate::render::{RenderEngine, TextureFX, TextureFXFields, uploadTile};
use jvm::image::BufferedImage;
use lwjgl::opengl::GL11;
use modloader::atlas::{self, AnimatedTile, Atlas};
use std::cell::{Cell, RefCell, RefMut};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

thread_local! {
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
    static UPLOADED: RefCell<HashMap<String, (i32, u32)>> = RefCell::new(HashMap::new());
    static PATHS: RefCell<HashMap<String, Rc<str>>> = RefCell::new(HashMap::new());
}

const ARGB_IMAGE: i32 = 2;

pub fn bind(engine: &RenderEngine, texture: &str)
{
    let Some(dynamic) = modloader::textures::get(texture)
    else
    {
        bindFile(engine, texture);
        return;
    };
    let (width, height): (i32, i32) = (dynamic.m_width as i32, dynamic.m_height as i32);

    let id: i32 = UPLOADED.with(|uploaded| {
        let mut uploaded: RefMut<HashMap<String, (i32, u32)>> = uploaded.borrow_mut();
        if !uploaded.contains_key(texture)
        {
            let image: Rc<BufferedImage> = Rc::new(BufferedImage::new(width, height, ARGB_IMAGE));
            uploaded.insert(texture.to_owned(), (engine.allocateAndSetupTexture(image), 0));
        }

        let entry: &mut (i32, u32) = uploaded.get_mut(texture).expect("texture was just inserted");
        if entry.1 != dynamic.m_version
        {
            let pixels: Vec<i32> = dynamic.m_pixels.iter().map(|pixel| *pixel as i32).collect();
            engine.bind(&pixels, width, height, entry.0);
            entry.1 = dynamic.m_version;
        }

        entry.0
    });
    GL11::glBindTexture(GL11::GL_TEXTURE_2D, id);
}

pub fn bindFile(engine: &RenderEngine, texture: &str)
{
    let path: Rc<str> = PATHS.with(|paths| {
        if let Some(path) = paths.borrow().get(texture)
        {
            return Rc::clone(path);
        }

        let path: Rc<str> = modloader::entities::modTexturePath(texture).map_or_else(|| texture.into(), Into::into);
        paths.borrow_mut().insert(texture.to_owned(), Rc::clone(&path));
        path
    });
    engine.bindTexture(engine.getTexture(&path));
}

struct ModSprites
{
    m_fx: TextureFXFields,
    m_engine: Weak<RenderEngine>,
}

impl TextureFX for ModSprites
{
    fn fx(&self) -> &TextureFXFields { &self.m_fx }

    fn onTick(&self)
    {
        if let Some(engine) = self.m_engine.upgrade()
        {
            animate(&engine);
        }
    }

    fn bindImage(&self, _textureManager: &RenderEngine) {}
}

pub fn register(engine: &Rc<RenderEngine>)
{
    if REGISTERED.get()
    {
        return;
    }

    REGISTERED.set(true);

    let fx: TextureFXFields = TextureFXFields::new(0);
    // zero stops vanilla copying these pixels
    fx.m_tileSize.set(0);
    engine.registerTextureFX(Rc::new(ModSprites { m_fx: fx, m_engine: Rc::downgrade(engine) }));
}

fn animate(engine: &RenderEngine)
{
    let sheets: [(Atlas, &str); 3] = [
        (Atlas::Terrain, atlas::TERRAIN_PATH),
        (Atlas::Items, atlas::ITEMS_PATH),
        (Atlas::Particles, atlas::PARTICLES_PATH),
    ];
    for (sheet, path) in sheets
    {
        let due: Vec<AnimatedTile> = atlas::animate(sheet);
        if due.is_empty()
        {
            continue;
        }

        GL11::glBindTexture(GL11::GL_TEXTURE_2D, engine.getTexture(path));

        for tile in &due
        {
            uploadTile(tile.m_x, tile.m_y, tile.m_size, &tile.m_rgba);
        }
    }
}
