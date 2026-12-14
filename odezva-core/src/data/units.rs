use crate::data::Real;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Interval<T> {
    pub start: T,
    pub end: T,
}

impl<T> Interval<T> {
    pub fn new(start: T, end: T) -> Self {
        Self { start, end }
    }
}

impl Interval<Real> {
    pub fn is_finite(&self) -> bool {
        self.start.is_finite() && self.end.is_finite()
    }

    pub fn is_non_negative(&self) -> bool {
        self.start <= self.end
    }

    pub fn is_positive(&self) -> bool {
        self.start < self.end
    }

    pub fn is_finite_and_positive(&self) -> bool {
        self.is_finite() && self.is_positive()
    }

    pub fn length(&self) -> Real {
        self.end - self.start
    }
}

impl<T> From<Interval<T>> for (T, T) {
    fn from(value: Interval<T>) -> Self {
        (value.start, value.end)
    }
}

impl<T> From<(T, T)> for Interval<T> {
    fn from(value: (T, T)) -> Self {
        Self {
            start: value.0,
            end: value.1,
        }
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Frequency(pub Real);

impl Frequency {
    pub fn is_finite_nonnegative(&self) -> bool {
        self.0.is_finite() && self.0 >= 0.0
    }
}

impl From<Frequency> for Real {
    fn from(value: Frequency) -> Self {
        value.0
    }
}

impl From<Real> for Frequency {
    fn from(value: Real) -> Self {
        Self(value)
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Length(pub Real);

impl From<Length> for Real {
    fn from(value: Length) -> Self {
        value.0
    }
}

impl From<Real> for Length {
    fn from(value: Real) -> Self {
        Self(value)
    }
}
