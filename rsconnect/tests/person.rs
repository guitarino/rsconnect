// use rsconnect::{reactive, reactive_derived};

// #[reactive(person, person_derived)]
// struct Person<Address: ToString> {
//     name: String,
//     address: Address,
// }

// #[reactive_derived(person_derived, person -> <Address: ToString>)]
// trait PersonDerived {
//     fn greeting(&self) -> String {
//         format!(
//             "Hello! My name is {} and my address is {}",
//             self.get_name(),
//             self.get_address().to_string()
//         )
//     }
// }

// #[test]
// fn person() {
//     let mut b = person::Reactive::new(Person {
//         name: "John Snow".to_string(),
//         address: "The Wall",
//     });

//     assert_eq!(
//         b.get_greeting(),
//         "Hello! My name is John Snow and my address is The Wall"
//     );

//     b.change_name(|name| {
//         *name = name.replace("Snow", "Smith");
//     });

//     assert_eq!(
//         b.get_greeting(),
//         "Hello! My name is John Smith and my address is The Wall"
//     );
// }
