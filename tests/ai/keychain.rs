use super::*;

#[test]
fn accounts_isolate_services_on_the_same_gateway() {
    let first = Url::parse("https://gateway.test/a/chat/completions").unwrap();
    let second = first.join("/b/chat/completions").unwrap();
    assert_ne!(account(&first), account(&second));
    assert_ne!(account(&first), first.origin().ascii_serialization());
}

#[test]
fn add_command_hex_encodes_the_key() {
    let url = Url::parse("https://gateway.test/v1/chat/completions").unwrap();
    let command = add_command(&url, "sk-a\"b'c");
    assert!(command.ends_with(" -X 736b2d6122622763\n"));
    assert!(!command.contains("sk-a"));
}
