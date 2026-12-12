use super::*;

#[test]
fn accounts_isolate_services_on_the_same_gateway() {
    let first = Url::parse("https://gateway.test/a/chat/completions").unwrap();
    let second = first.join("/b/chat/completions").unwrap();
    assert_ne!(account(&first), account(&second));
    assert_ne!(account(&first), first.origin().ascii_serialization());
}
