# sources/netease Specification

## Purpose
网易云音乐音源（`NeteaseMusicClient`）：搜索走明文 cloudsearch 接口并回退 web 搜索，播放地址先取 enhance 接口再退外链，付费曲目按最终地址含 `/404` 丢弃，歌词取 song/lyric，歌单按 detail 加 song/detail 分批拉取。依据 `src-tauri/src/sources/netease.rs`。

## Requirements

### Requirement: 搜索必须走明文接口并回退 web 搜索

搜索必须以表单 POST 请求 `music.163.com/api/cloudsearch/pc`，结果为空时回退 `music.163.com/api/search/get/web`；请求只需 Referer，不做 eapi/weapi 加密。

#### Scenario: cloudsearch 有结果
- **WHEN** cloudsearch 返回结果
- **THEN** 使用该结果

#### Scenario: cloudsearch 为空
- **WHEN** cloudsearch 返回空结果
- **THEN** 改用 web 搜索接口

### Requirement: 播放地址必须先 enhance 再退外链

下载地址必须先请求 `music.163.com/api/song/enhance/player/url`，失败时回退 `music.163.com/api/song/media/outer/url?id={id}.mp3`。

#### Scenario: enhance 返回地址
- **WHEN** enhance 接口返回可用地址
- **THEN** 使用该地址

#### Scenario: enhance 无地址
- **WHEN** enhance 接口不可用
- **THEN** 使用外链兜底地址

### Requirement: 付费曲目必须按最终地址判定并丢弃

必须用 `http::probe` 校验地址，且当 `probe.final_url` 含 `/404` 时判定为付费曲目并丢弃。

#### Scenario: 付费曲目
- **WHEN** probe 的最终地址包含 `/404`
- **THEN** 该首被丢弃

#### Scenario: 免费曲目
- **WHEN** probe 通过且最终地址不含 `/404`
- **THEN** 该首保留

### Requirement: 歌词必须取自 song/lyric 接口

歌词必须请求 `music.163.com/api/song/lyric?id={id}&lv=1&kv=0&tv=-1`。

#### Scenario: 有歌词
- **WHEN** 接口返回歌词
- **THEN** `song.lyric` 为该内容

### Requirement: 歌单解析必须分批拉取歌曲详情

`parse_playlist` 必须支持从查询参数、fragment 或 `playlist` 路径段解析歌单 ID，请求 `music.163.com/api/v6/playlist/detail`（`n=1000`）取歌曲 ID，再按每批 100 个请求 `music.163.com/api/v3/song/detail`。

#### Scenario: 歌单曲目超过 100 首
- **WHEN** 歌单含超过 100 个歌曲 ID
- **THEN** 按 100 个一批分批请求详情

#### Scenario: 歌单链接形态
- **WHEN** 链接以查询参数、fragment 或 `playlist` 路径段给出 ID
- **THEN** 都能解析出歌单 ID

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 5，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 5 构建并保持原始顺序
