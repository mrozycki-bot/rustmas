//! The size of uploaded pictures.

/// The size a picture of `width` x `height` is scaled to so that its long side is at most `max`.
/// Smaller pictures are not enlarged.
pub fn fit_within(width: u32, height: u32, max: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= max || long == 0 {
        return (width, height);
    }
    let scale = |side: u32| {
        let scaled = (u64::from(side) * u64::from(max) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(scaled.max(1)).expect("it is at most max")
    };
    (scale(width), scale(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_scaled_to_the_long_side_and_never_enlarged() {
        assert_eq!(fit_within(4000, 3000, 1920), (1920, 1440));
        assert_eq!(fit_within(3000, 4000, 1920), (1440, 1920));
        assert_eq!(fit_within(1920, 1080, 1920), (1920, 1080));
        assert_eq!(fit_within(640, 480, 1920), (640, 480));
        assert_eq!(fit_within(10_000, 1, 1920), (1920, 1));
        assert_eq!(fit_within(0, 0, 1920), (0, 0));
    }
}
