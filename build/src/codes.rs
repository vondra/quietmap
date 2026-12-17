//! Named persisted schema codes shared between OSM/structure/road/rail writers and readers.

pub use crate::roads::observation::CountBasis;
pub use physics::emission::rail::RailType;

/// dev4's `traffic_estimated` bits of a row whose four categories (light, medium, heavy,
/// motorcycle) all come from a prior.
pub const ALL_CATEGORIES_ESTIMATED: u8 = 15;

/// Persisted `usage` code on railway rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RailUsage {
    Main = 0,
    Branch = 1,
    Industrial = 2,
    Other = 3,
    Tourism = 4,
}

/// Persisted `service` code on railway rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RailService {
    None = 0,
    Yard = 1,
    Siding = 2,
    Spur = 3,
    Crossover = 4,
}

/// Persisted `traffic_mode` code on railway rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RailTrafficMode {
    Unknown = 0,
    Passenger = 1,
    Freight = 2,
    Mixed = 3,
}

/// Persisted `road_class` code on road rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RoadClass {
    Motorway = 0,
    Trunk = 1,
    Primary = 2,
    Secondary = 3,
    Tertiary = 4,
    Residential = 5,
    LivingStreet = 6,
    Service = 7,
    Track = 8,
    Unclassified = 9,
    MotorwayLink = 10,
    TrunkLink = 11,
    PrimaryLink = 12,
}

/// Persisted `access` code on road rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RoadAccess {
    Yes = 0,
    Private = 1,
    No = 2,
    Destination = 3,
    MotorVehicleNo = 4,
    Permissive = 5,
    Customers = 6,
    Agricultural = 7,
    Forestry = 8,
}

/// Persisted `height_source` code on structure rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum HeightSource {
    Mapped = 0,
    Floors = 1,
    AreaDefault = 2,
    Measured = 3,
    FallbackDefault = 4,
    Overture = 5,
    WallDefault = 8,
    OfficialWall = 9,
}

/// Persisted `building_type` code on building rows (matches `physics::emission::settlement`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BuildingType {
    Residential = 0,
    Commercial = 1,
    Warehouse = 2,
    School = 3,
    Hospital = 4,
    Worship = 5,
    Hotel = 6,
    ParkingStructure = 7,
    Farm = 8,
    Public = 9,
    Silent = 10,
    House = 11,
    FoodRetail = 12,
    Hospitality = 13,
}

impl BuildingType {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Commercial,
            2 => Self::Warehouse,
            3 => Self::School,
            4 => Self::Hospital,
            5 => Self::Worship,
            6 => Self::Hotel,
            7 => Self::ParkingStructure,
            8 => Self::Farm,
            9 => Self::Public,
            10 => Self::Silent,
            11 => Self::House,
            12 => Self::FoodRetail,
            13 => Self::Hospitality,
            _ => Self::Residential,
        }
    }
}
