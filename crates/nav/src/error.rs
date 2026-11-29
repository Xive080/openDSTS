//! Errores del crate.
use std::fmt;

/// Error de navegacion: construccion, formato de texto o consulta de ruta.
#[derive(Clone, Debug, PartialEq)]
pub enum NavError {
    /// Parametros invalidos (tamano, celda, valores no finitos...).
    Invalid(String),
    /// Error de lectura del formato `navmesh 1` (linea 1-based).
    Parse { line: usize, msg: String },
    /// Error al leer el mapa de origen del bake.
    Map(String),
}

impl fmt::Display for NavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NavError::Invalid(m) => write!(f, "navegacion invalida: {m}"),
            NavError::Parse { line, msg } => write!(f, "navmesh linea {line}: {msg}"),
            NavError::Map(m) => write!(f, "mapa: {m}"),
        }
    }
}
impl std::error::Error for NavError {}

/// Por que no hay ruta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathError {
    /// Inicio o destino con coordenadas no finitas.
    BadInput,
    /// No hay celda navegable cerca del inicio (dentro del radio de ajuste).
    NoStart,
    /// No hay celda navegable cerca del destino.
    NoGoal,
    /// Inicio y destino estan en regiones desconectadas.
    NoPath,
    /// Se agoto `max_expansions`.
    TooFar,
}
impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PathError::BadInput => "coordenadas no finitas",
            PathError::NoStart => "el inicio no esta cerca de zona navegable",
            PathError::NoGoal => "el destino no esta cerca de zona navegable",
            PathError::NoPath => "no hay camino entre inicio y destino",
            PathError::TooFar => "busqueda abandonada por limite de expansiones",
        })
    }
}
impl std::error::Error for PathError {}
