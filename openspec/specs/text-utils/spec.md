# text-utils Specification

## Purpose
文本与数值工具：文件名清理、时长格式化与解析、文本规整、HTML 实体解码、体积格式化、歌手拆分与当前时间。依据 `src-tauri/src/util.rs`。

## Requirements

### Requirement: sanitize_filename 必须生成安全的 Windows 文件名

必须把 `[\\/:*?"<>|\r\n\t]` 替换为下划线，把连续两个及以上的 `-` 折叠为一个 `-`，再依次 `trim`、去掉首尾点、去掉结尾空格与点；结果为空时返回「未命名」；字符数超过 120 时取前 120 个字符。

#### Scenario: 含非法字符
- **WHEN** 输入 `a/b:c*d?e`
- **THEN** 返回 `a_b_c_d_e`

#### Scenario: 只剩点与空白
- **WHEN** 输入 `  ..  `
- **THEN** 返回 `未命名`

#### Scenario: 超长文件名
- **WHEN** 输入超过 120 个字符
- **THEN** 返回前 120 个字符（按字符而非字节截断）

### Requirement: hms 必须按时长选择格式

`hms(seconds)` 在小时数大于 0 时输出 `hh:mm:ss`，否则输出 `mm:ss`；`hms_ms(ms)` 等于 `hms(ms / 1000)`。

#### Scenario: 不足一小时
- **WHEN** 调用 `hms(225)`
- **THEN** 返回 `03:45`

#### Scenario: 超过一小时
- **WHEN** 调用 `hms(3723)`
- **THEN** 返回 `01:02:03`

### Requirement: parse_duration_text 必须兼容多种时长文本

必须先把全角冒号归一为半角；空串或 `NULL` 返回 0；含 `:` 时按 1 段、2 段、3 段及以上解析（3 段及以上取最后三段）；否则按浮点数解析，解析失败返回 0。

#### Scenario: mm:ss
- **WHEN** 输入 `03:45`
- **THEN** 返回 225

#### Scenario: hh:mm:ss
- **WHEN** 输入 `1:02:03`
- **THEN** 返回 3723

#### Scenario: 纯秒数
- **WHEN** 输入 `225`
- **THEN** 返回 225

#### Scenario: 空值
- **WHEN** 输入为空串或 `NULL`
- **THEN** 返回 0

### Requirement: legalize 必须规整显示文本

`legalize` 必须先做 HTML 实体解码，丢弃控制字符，把连续空格与全角空格折叠为单个半角空格，最后 `trim`；入参为 `None` 时返回空串。

#### Scenario: 含控制字符与多余空白
- **WHEN** 输入含换行与连续空格
- **THEN** 控制字符被丢弃，空白折叠为单个空格并去除首尾空白

### Requirement: decode_entities 必须轻量解码 HTML 实体

不含 `&` 时必须原样返回；必须支持 `amp`、`lt`、`gt`、`quot`、`apos`、`nbsp` 与 `#十进制`、`#x十六进制`；只在 `&` 之后的 12 个字符窗口内查找 `;`，无法识别时原样输出。

#### Scenario: 命名实体
- **WHEN** 输入 `a&amp;b`
- **THEN** 返回 `a&b`

#### Scenario: 数字实体
- **WHEN** 输入 `&#65;`
- **THEN** 返回 `A`

#### Scenario: 无法识别
- **WHEN** 输入含 `&` 但 12 字符窗口内没有 `;`
- **THEN** 原样输出

### Requirement: byte2mb 必须格式化体积

体积小于等于 0 时返回 `NULL`，否则返回保留两位小数的 `{n} MB`。

#### Scenario: 正常体积
- **WHEN** 输入 1048576
- **THEN** 返回 `1.00 MB`

#### Scenario: 零体积
- **WHEN** 输入 0
- **THEN** 返回 `NULL`

### Requirement: split_singers 必须拆分组合歌手

必须按 `、`、`,`、`，`、`/`、`&`、`;` 拆分，逐项 `trim` 并丢弃空项；拆分结果为空且原串非空白时返回仅含原串的单元素列表。

#### Scenario: 多歌手
- **WHEN** 输入 `周杰伦、林俊杰`
- **THEN** 返回两个元素

#### Scenario: 无分隔符
- **WHEN** 输入 `周杰伦`
- **THEN** 返回仅含 `周杰伦` 的列表

### Requirement: now_secs 必须返回当前 Unix 秒数

`now_secs` 必须返回自 Unix 纪元起的秒数，取不到时返回 0。

#### Scenario: 正常调用
- **WHEN** 调用 `now_secs`
- **THEN** 返回当前 Unix 秒数
