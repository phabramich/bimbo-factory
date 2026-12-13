use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum EntityType {
    // Spatial & Datums (7)
    Site,
    Building,
    Section,
    Storey,
    GridAxis,
    Space,
    Zone,
    // Catalog / Types (7 in v0.3.0)
    Material,
    AssemblyType,
    ProfileType,
    OpeningType,
    CurtainWallType,
    StairType,
    FamilyType,
    // Architecture (10)
    Wall,
    Opening,
    Slab,
    Roof,
    CurtainWall,
    Stair,
    Ramp,
    Railing,
    Shaft,
    Covering,
    // Structure (4)
    Column,
    Member,
    Footing,
    Reinforcement,
    // MEP Graph (3)
    MepSystem,
    MepNode,
    MepSegment,
    // Universal Instances & Groups (2)
    FamilyInstance,
    Group,
    // Site & Massing (3)
    Terrain,
    SiteElement,
    Mass,
    // Lifecycle & Federation (2)
    Phase,
    ModelLink,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MaterialCategory {
    Concrete,
    Brick,
    Timber,
    Steel,
    Glass,
    Gypsum,
    Insulation,
    Finish,
    Earth,
    Plastic,
    Copper,
    Aluminum,
    Stone,
    Membrane,
    Other,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum LayerRole {
    Structure,
    Insulation,
    Finish,
    Membrane,
    AirGap,
    VaporBarrier,
    Cladding,
    Other,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum AssemblyUsage {
    Wall,
    Slab,
    Roof,
    Ceiling,
    Covering,
    Terrain,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ProfileUsage {
    Structural,
    Mullion,
    Railing,
    Pipe,
    Duct,
    CableTray,
    Conduit,
    Other,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum BuildingKind {
    Residential,
    Commercial,
    Industrial,
    Mixed,
    Parking,
    Public,
    Utility,
    #[default]
    Other,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum StoreyKind {
    Basement,
    Ground,
    #[default]
    Typical,
    Technical,
    Mezzanine,
    Attic,
    Roof,
    Other,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum WallAlignment {
    #[default]
    Center,
    Left,
    Right,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum WallSide {
    #[default]
    Left,
    Right,
    Center,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum JoinPolicy {
    #[default]
    Auto,
    None,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum OpeningKind {
    Door,
    Window,
    Gate,
    Skylight,
    Void,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum OpeningOperation {
    #[default]
    SingleSwing,
    DoubleSwing,
    Sliding,
    Pocket,
    Folding,
    TiltTurn,
    Casement,
    Awning,
    Fixed,
    Revolving,
    Overhead,
    Other,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum SlabKind {
    Floor,
    Ceiling,
    Roof,
    Foundation,
    Balcony,
    Landing,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum SpaceFunction {
    Living,
    Kitchen,
    Bedroom,
    Bathroom,
    Corridor,
    Lobby,
    Office,
    Retail,
    Technical,
    Stairwell,
    Elevator,
    Parking,
    Storage,
    Balcony,
    Terrace,
    Other,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ZoneKind {
    Apartment,
    CommercialUnit,
    CommonArea,
    FireCompartment,
    HvacZone,
    Section,
    Acoustic,
    Security,
    Tenancy,
    Other,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum StairConstruction {
    #[default]
    Monolithic,
    Precast,
    SteelStringer,
    Timber,
    Cantilever,
    Other,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MemberRole {
    Beam,
    Girder,
    Joist,
    Brace,
    Strut,
    Purlin,
    TrussChord,
    TrussWeb,
    Lintel,
    Tie,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum SectionJustify {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum FootingKind {
    Pad,
    Strip,
    Pile,
    PileCap,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ClassificationSystem {
    Ksi,
    Uniclass,
    OmniClass,
    MasterFormat,
    Ifc,
    Custom,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MeshFormat {
    Glb,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum BrepFormat {
    Step,
    Brep,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MepDomain {
    HvacSupply,
    HvacExhaust,
    HvacReturn,
    HvacOutside,
    ColdWater,
    HotWater,
    Sewage,
    StormDrain,
    Heating,
    Cooling,
    Gas,
    FireSuppression,
    Power,
    Lighting,
    Data,
    FireAlarm,
    LowVoltage,
    Earthing,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum FlowDirection {
    In,
    Out,
    #[default]
    Bidirectional,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ComponentCategory {
    Furniture,
    Casework,
    Sanitary,
    Drain,
    HvacTerminal,
    HvacEquipment,
    PlumbingEquipment,
    PipeFitting,
    DuctFitting,
    Valve,
    Damper,
    Meter,
    ElectricalPanel,
    Outlet,
    Switch,
    Lighting,
    Sensor,
    Actuator,
    Sprinkler,
    TelecomRack,
    StructuralConnection,
    DoorAssembly,
    WindowAssembly,
    PrefabModule,
    Vegetation,
    SiteFurniture,
    Generic,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum HostingMode {
    #[default]
    Free,
    Floor,
    WallFace,
    Ceiling,
    Surface,
    Opening,
    Inline,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MepNodeKind {
    #[default]
    Junction,
    Elbow,
    Tee,
    Cross,
    Reducer,
    Cap,
    Transition,
    RiserAnchor,
    FreeEnd,
    Port,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MepSegmentKind {
    Pipe,
    Duct,
    CableTray,
    Conduit,
    Cable,
    Wire,
    Busbar,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum CoveringKind {
    Cladding,
    Flooring,
    Ceiling,
    Screed,
    Insulation,
    Roofing,
    Baseboard,
    Plaster,
    Other,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum GroupKind {
    TypicalApartment,
    TypicalFloor,
    PrefabModule,
    Truss,
    Core,
    Assembly,
    #[default]
    Generic,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum SiteElementKind {
    Road,
    Sidewalk,
    Parking,
    Plaza,
    Landscape,
    Water,
    Parcel,
    Setback,
    Fence,
    RetainingWall,
    UtilityZone,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MassOperation {
    #[default]
    Solid,
    Plus,
    Minus,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MassUsage {
    Residential,
    Commercial,
    Parking,
    Social,
    Technical,
    Mixed,
    #[default]
    Other,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum PhaseKind {
    Existing,
    Demolition,
    NewConstruction,
    Stage,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Discipline {
    Ar,
    Kr,
    Mep,
    Site,
    Master,
    #[default]
    Other,
}
