use crate::data::Float;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Frequency(Float);

pub struct InvalidFrequency;

impl Frequency {
    pub fn new(f: Float) -> Result<Self, InvalidFrequency> {
        if f < 0.0 {
            return Err(InvalidFrequency);
        }

        Ok(Self(f))
    }
}

impl From<Frequency> for Float {
    fn from(value: Frequency) -> Self {
        value.0
    }
}

impl From<Float> for Frequency {
    fn from(value: Float) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FrequencyRange(Frequency, Frequency);

pub struct InvalidFrequencyRange;

impl FrequencyRange {
    pub fn new(f0: Frequency, f1: Frequency) -> Result<Self, InvalidFrequencyRange> {
        if f1 < f0 {
            return Err(InvalidFrequencyRange);
        }

        Ok(Self(f0, f1))
    }
}

impl From<FrequencyRange> for (Frequency, Frequency) {
    fn from(value: FrequencyRange) -> Self {
        (value.0, value.1)
    }
}

impl TryFrom<(Frequency, Frequency)> for FrequencyRange {
    type Error = InvalidFrequencyRange;

    fn try_from(value: (Frequency, Frequency)) -> Result<Self, Self::Error> {
        FrequencyRange::new(value.0, value.1)
    }
}
