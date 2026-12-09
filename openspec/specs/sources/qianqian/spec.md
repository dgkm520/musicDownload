# sources/qianqian Specification

## Purpose
千千音乐音源（`QianqianMusicClient`）：搜索与歌单接口都需要 md5 签名与时间戳，APPID 与密钥为硬编码常量，音质按 3000/320/128/64 逐档取地址，歌词取条目 lyric 地址并在歌手缺失时从歌词回捞。依据 `src-tauri/src/sources/qianqian.rs`。

## Requirements

### Requirement: 请求必须携带时间戳与 md5 签名

请求 URL 必须追加 `timestamp` 与 `sign`；`sign` 为「按键名排序后拼接的参数串 + 固定 SECRET」的 md5；APPID 与 SECRET 为硬编码常量。

#### Scenario: 发起搜索
- **WHEN** 请求 `music.91q.com/v1/search`
- **THEN** URL 含 `timestamp` 与按上述规则计算的 `sign`

### Requirement: 下载地址必须按音质逐档探测

必须通过 `music.91q.com/v1/song/tracklink` 按 `3000` → `320` → `128` → `64` 的顺序取地址，逐档 probe，取第一个可用的地址。

#### Scenario: 高音质可用
- **WHEN** `3000` 档地址 probe 通过
- **THEN** 使用该档地址

#### Scenario: 高音质不可用
- **WHEN** `3000` 档 probe 失败
- **THEN** 依次尝试 `320`、`128`、`64`

### Requirement: 歌词必须取自条目 lyric 地址

歌词必须请求条目给出的 `lyric` 地址；当歌手字段为空时，必须从歌词的 `[ar:]` 标签回捞歌手名。

#### Scenario: 有歌词
- **WHEN** 条目带 `lyric` 地址
- **THEN** `song.lyric` 为该地址返回的内容

#### Scenario: 歌手为空
- **WHEN** 条目的歌手字段为空但歌词含 `[ar:]`
- **THEN** 歌手名取自歌词标签

### Requirement: 歌单解析必须使用同样的签名

`parse_playlist` 必须解析歌单 ID 并请求 `music.91q.com/v1/tracklist/info`，签名规则与搜索一致。

#### Scenario: 歌单链接
- **WHEN** 传入千千歌单链接
- **THEN** 解析 ID 并以签名请求取回曲目

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
