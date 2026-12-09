# craft-license

离线试用期检查库，无界面依赖。首次调用登记日期，28 天后返回错误。

```rust
use craft_license::{TrialRecord, check_startup};

// record_path 由调用方指定，放在应用安装目录之外。
check_startup(TrialRecord::File(&record_path))?;
```

macOS 可改用 `TrialRecord::Keychain("com.example.app.license")`。发布版和开发版何时检查由调用方决定；升级时应保持存储路径或钥匙串服务名不变。
