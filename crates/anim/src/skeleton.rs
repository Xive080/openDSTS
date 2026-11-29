//! Esqueleto (nombres, jerarquía, reposo) y máscaras de huesos.
use crate::{AnimError, Pose};

#[derive(Debug, Clone)]
pub struct Skeleton {
    pub names: Vec<String>,
    pub parents: Vec<Option<usize>>,
    pub rest: Vec<Pose>,
}

impl Skeleton {
    /// Valida longitudes, padres en rango, nombres únicos y ausencia de ciclos.
    pub fn new(names: Vec<String>, parents: Vec<Option<usize>>, rest: Vec<Pose>) -> Result<Skeleton, AnimError> {
        let n = names.len();
        if parents.len() != n || rest.len() != n {
            return Err(AnimError::new("esqueleto: nombres, padres y reposo con distinta longitud"));
        }
        for (i, p) in parents.iter().enumerate() {
            if let Some(p) = p {
                if *p >= n || *p == i {
                    return Err(AnimError::new(format!("esqueleto: padre inválido en la junta {i}")));
                }
            }
        }
        for i in 0..n {
            let (mut cur, mut steps) = (i, 0);
            while let Some(p) = parents[cur] {
                cur = p;
                steps += 1;
                if steps > n {
                    return Err(AnimError::new("esqueleto: ciclo en la jerarquía"));
                }
            }
        }
        for (i, a) in names.iter().enumerate() {
            if names[..i].contains(a) {
                return Err(AnimError::new(format!("esqueleto: nombre de junta repetido '{a}'")));
            }
        }
        Ok(Skeleton { names, parents, rest })
    }
    pub fn len(&self) -> usize {
        self.names.len()
    }
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
    pub fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }
    /// La junta `j` y todos sus descendientes.
    pub fn subtree(&self, j: usize) -> Vec<usize> {
        (0..self.len())
            .filter(|&i| {
                let (mut cur, mut steps) = (i, 0);
                loop {
                    if cur == j {
                        return true;
                    }
                    match self.parents[cur] {
                        Some(p) if steps <= self.len() => {
                            cur = p;
                            steps += 1;
                        }
                        _ => return false,
                    }
                }
            })
            .collect()
    }
    /// Máscara por huesos. Cada especificación es `nombre` (solo ese hueso) o `nombre+` (hueso y descendientes);
    /// un prefijo `-` resta (pone el peso a 0). Un nombre inexistente es un error.
    pub fn mask(&self, specs: &[String]) -> Result<Vec<f32>, AnimError> {
        let mut m = vec![0.0f32; self.len()];
        for s in specs {
            let (neg, s) = s.strip_prefix('-').map_or((false, s.as_str()), |r| (true, r));
            let (name, tree) = s.strip_suffix('+').map_or((s, false), |r| (r, true));
            let j = self.index(name).ok_or_else(|| AnimError::new(format!("máscara: hueso '{name}' no existe")))?;
            let set = if tree { self.subtree(j) } else { vec![j] };
            for k in set {
                m[k] = if neg { 0.0 } else { 1.0 };
            }
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub fn demo() -> Skeleton {
        let n = ["root", "spine", "armL", "handL", "armR", "legL"].map(String::from).to_vec();
        let p = vec![None, Some(0), Some(1), Some(2), Some(1), Some(0)];
        Skeleton::new(n, p, vec![Pose::IDENTITY; 6]).unwrap()
    }
    #[test]
    fn subarbol_y_mascara() {
        let s = demo();
        assert_eq!(s.subtree(1), vec![1, 2, 3, 4]);
        assert_eq!(s.mask(&["spine+".into(), "-armR".into()]).unwrap(), vec![0.0, 1.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(s.mask(&["legL".into()]).unwrap()[5], 1.0);
        assert!(s.mask(&["nada".into()]).is_err());
    }
    #[test]
    fn rechaza_esqueletos_rotos() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let r = |k| vec![Pose::IDENTITY; k];
        assert!(Skeleton::new(n(&["a", "b"]), vec![None], r(2)).is_err());
        assert!(Skeleton::new(n(&["a", "b"]), vec![Some(1), Some(0)], r(2)).is_err()); // ciclo
        assert!(Skeleton::new(n(&["a"]), vec![Some(0)], r(1)).is_err()); // padre a sí mismo
        assert!(Skeleton::new(n(&["a", "b"]), vec![None, Some(9)], r(2)).is_err());
        assert!(Skeleton::new(n(&["a", "a"]), vec![None, None], r(2)).is_err());
    }
}
