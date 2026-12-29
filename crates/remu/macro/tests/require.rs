use remu_macro::{require, require_power_of_two};
use std::cell::Cell;

#[test]
fn evaluates_the_condition_once_and_formats_only_on_failure() {
    fn check(calls: &Cell<u32>, messages: &Cell<u32>) -> Result<u32, String> {
        let next = || {
            calls.set(calls.get() + 1);
            calls.get()
        };
        let limit = 1;
        require!(next() <= limit, "limit {limit}, got {}", {
            messages.set(messages.get() + 1);
            calls.get()
        });
        Ok(calls.get())
    }

    let calls = Cell::new(0);
    let messages = Cell::new(0);
    assert_eq!(check(&calls, &messages), Ok(1));
    assert_eq!(messages.get(), 0);
    assert_eq!(check(&calls, &messages).unwrap_err(), "limit 1, got 2");
    assert_eq!(calls.get(), 2);
    assert_eq!(messages.get(), 1);
}

#[test]
fn returns_the_supplied_error_type() {
    fn check(value: u32) -> std::io::Result<()> {
        require!(
            value > 0,
            std::io::Error::from(std::io::ErrorKind::InvalidInput)
        );
        Ok(())
    }

    assert_eq!(
        check(0).unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
}

#[test]
fn power_of_two_requires_a_positive_value_at_or_above_the_minimum() {
    fn check(value: i32, minimum: i32) -> Result<(), String> {
        require_power_of_two!("width", value, minimum);
        Ok(())
    }

    for value in [i32::MIN, -2, -1, 0] {
        assert!(check(value, i32::MIN).is_err());
    }
    check(1, 1).unwrap();
    check(4, 4).unwrap();
    check(8, 5).unwrap();
    for value in [2, 6] {
        assert_eq!(
            check(value, 4).unwrap_err(),
            format!("width must be a power of two >= 4, got {value}")
        );
    }
}

#[test]
fn power_of_two_evaluates_operands_once_and_the_name_only_on_failure() {
    let mut names = 0;
    let mut values = 0;
    let mut minima = 0;
    let mut check = |value: u32| -> Result<(), String> {
        require_power_of_two!(
            {
                names += 1;
                "sets"
            },
            {
                values += 1;
                value
            },
            {
                minima += 1;
                0
            },
        );
        Ok(())
    };

    check(1 << 31).unwrap();
    assert_eq!(
        check(0).unwrap_err(),
        "sets must be a power of two >= 0, got 0"
    );
    assert_eq!((names, values, minima), (1, 2, 2));
}
