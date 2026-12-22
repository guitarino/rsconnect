use rsconnect_macros::{reactive, reactive_derived};

#[reactive(person, person_derived)]
struct Person<Address: ToString + 'static> {
    name: String,
    address: Address,
}

#[reactive_derived(person_derived, person -> <Address: ToString>)]
trait PersonDerived {
    fn greeting(&self) -> String {
        format!(
            "Hello! My name is {} and my address is {}",
            *self.get_name(),
            self.get_address().to_string()
        )
    }
}

#[test]
fn person_name_change_updates_greeting() {
    let mut b = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall",
    });

    assert_eq!(
        *b.get_greeting(),
        "Hello! My name is John Snow and my address is The Wall"
    );

    b.change_name(|name| {
        *name = name.replace("Snow", "Smith");
    });

    assert_eq!(
        *b.get_greeting(),
        "Hello! My name is John Smith and my address is The Wall"
    );
}

#[test]
fn person_address_change_updates_greeting() {
    let mut b = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall",
    });

    b.change_address(|address| *address = "Winterfell");

    assert_eq!(
        *b.get_greeting(),
        "Hello! My name is John Snow and my address is Winterfell"
    );
}

#[test]
fn person_with_owned_address_works() {
    let mut b = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall".to_string(),
    });

    assert_eq!(
        *b.get_greeting(),
        "Hello! My name is John Snow and my address is The Wall"
    );

    b.change_address(|address| *address = "Winterfell".to_string());

    assert_eq!(
        *b.get_greeting(),
        "Hello! My name is John Snow and my address is Winterfell"
    );
}

#[test]
fn person_greeting_is_stable_across_moves() {
    let b = person::Reactive::new(Person {
        name: "John Snow".to_string(),
        address: "The Wall",
    });

    let boxed = Box::new(b);
    assert_eq!(
        *boxed.get_greeting(),
        "Hello! My name is John Snow and my address is The Wall"
    );

    let mut moved = *boxed;
    moved.change_name(|name| *name = name.replace("Snow", "Smith"));

    assert_eq!(
        *moved.get_greeting(),
        "Hello! My name is John Smith and my address is The Wall"
    );
}
