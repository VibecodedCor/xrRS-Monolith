//! What rays see, in main memory: the level, and models with bones.

/// Triangles of one material
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub first_index: u32,
    pub indices: u32,
    /// Number of the shader in the level
    pub material: u32,
    pub steps: f32,
    /// Its picture says where nothing is.
    pub holes: bool,
}
/// Something that is built once and stands in one or more places
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub first_part: u32,
    pub parts: u32,
}
/// Where a shape stands: the first three rows of the matrix that a point is a column for
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub shape: u32,
    pub transform: [f32; 12],
}
#[derive(Default)]
pub struct Level {
    pub corners: Vec<[f32; 3]>,
    pub uvs: Vec<[i16; 2]>,
    /// Of `corners`
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
    pub shapes: Vec<Shape>,
    pub places: Vec<Place>,
}

pub const HERE: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];


/// A part of a model with bones: vertices as `rays.hlsl` moves them
#[derive(Default)]
pub struct Mesh {
    /// Place, four numbers of bones, four weights
    pub corners: Vec<Corner>,
    pub indices: Vec<u16>,
    /// The highest number of a bone, and one more
    pub bones: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub at: [f32; 3],
    pub bones: [u8; 4],
    pub weights: [u8; 4],
}
/// The axes of a bone, and where it is
pub type Bone = [[f32; 3]; 4];
/// One of those in a picture
#[derive(Clone)]
pub struct Moving {
    pub mesh: std::sync::Arc<Mesh>,
    pub transform: [f32; 12],
    /// Where its bones begin in the list of all, and how many. None: nothing in it bends.
    pub bones: Option<[u32; 2]>,
    /// The body of the player, which throws no shadow on what is in the hands
    pub is_player: bool,
}
/// The camera, the light and the settings of a picture
#[derive(Clone, Copy, Default)]
pub struct View {
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    /// How far a place reaches to right and up for each metre in front, and where the middle of the picture is
    pub lens: [f32; 4],
    /// The same for what is in the hands
    pub lens_hands: [f32; 4],
    /// From the world to the picture, for rows
    pub full: [f32; 16],
    /// Where the sun is
    pub sun: [f32; 3],
    pub sun_color: [f32; 3],
    /// How bright the sky is that is multiplied with the answer
    pub sky_light: f32,
    /// Of the sun and the sky as shaders multiply them with a surface, for what mirrors show
    pub sun_light: [f32; 3],
    pub sky_color: [f32; 3],
    /// How much fog there is: this much, and so much more for each metre
    pub fog: [f32; 2],
    pub fog_color: [f32; 3],
    /// No shaders of mods for mirrors: rays make puddles where it is wet (0 to 1), and find the sky too
    pub alone: bool,
    pub wet: f32,
    pub want_sun: bool,
    pub want_sky: bool,
    /// For each pixel; 0 is one for every other pixel
    pub sky_rays: u32,
    /// How much light that is thrown back counts
    pub bounce: f32,
}
