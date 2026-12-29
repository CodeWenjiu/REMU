#[macro_export]
macro_rules! require {
    ($condition:expr, $message:literal $(, $($args:tt)*)?) => {
        $crate::require!($condition, format!($message $(, $($args)*)?))
    };
    ($condition:expr, $error:expr $(,)?) => {
        if !$condition {
            return ::core::result::Result::Err($error);
        }
    };
}

#[macro_export]
macro_rules! require_power_of_two {
    ($name:expr, $value:expr, $minimum:expr $(,)?) => {{
        let value = $value;
        let minimum = $minimum;
        $crate::require!(
            value >= minimum && value > 0 && (value & (value - 1)) == 0,
            "{} must be a power of two >= {}, got {}",
            $name,
            minimum,
            value
        );
    }};
}
