// host work runs outside the watchdog
mod limits
{
    // ic2 reactor blast checks about 650
    pub const SPAN: f64 = 1024.0;
    // ic2 reactor reaches 160
    pub const POWER: f32 = 256.0;
}

pub(crate) fn check(min: [f64; 3], max: [f64; 3]) -> Result<(), String>
{
    for (low, high) in min.into_iter().zip(max)
    {
        let span: f64 = high - low;
        let bounded: bool = low.is_finite() && high.is_finite() && span.abs() <= limits::SPAN;
        if !bounded
        {
            return Err(format!(
                "an area from {min:?} to {max:?} is past the limit of {} blocks an axis",
                limits::SPAN
            ));
        }
    }

    Ok(())
}

pub(crate) fn blocks(min: [i32; 3], max: [i32; 3]) -> Result<(), String>
{
    check(min.map(f64::from), max.map(f64::from))
}

pub(crate) fn radius(radius: f64) -> Result<(), String>
{
    if !(0.0..=limits::SPAN / 2.0).contains(&radius)
    {
        return Err(format!("radius {radius} must lie in 0..={}", limits::SPAN / 2.0));
    }

    Ok(())
}

pub(crate) fn power(power: f32) -> Result<(), String>
{
    if !(0.0..=limits::POWER).contains(&power)
    {
        return Err(format!("explosion power {power} must lie in 0..={}", limits::POWER));
    }

    Ok(())
}
