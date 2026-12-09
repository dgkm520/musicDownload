# sources/qq Specification

## Purpose
QQ 音乐音源（`QQMusicClient`）：搜索走 musicu.fcg JSON 接口，一次请求取回全部音质档位的 vkey 地址，匿名态下 vkey 为空会整源返回空列表，歌词为 base64 编码，歌单走 qzone 歌单接口。依据 `src-tauri/src/sources/qq.rs`。

## Requirements

### Requirement: 搜索必须走 musicu.fcg 接口

搜索必须以 JSON POST 请求 `u.y.qq.com/cgi-bin/musicu.fcg`；请求体 `comm` 段使用硬编码的 `QIMEI36` 与 uid 兜底常量，不依赖用户 cookie。

#### Scenario: 关键词搜索
- **WHEN** 以关键词调用 `search`
- **THEN** 请求 musicu.fcg 且 `comm` 段带硬编码常量

### Requirement: 必须一次取回全部档位并丢弃空地址

必须通过 vkey 接口一次请求取回全部音质档位，按从高到低保留非空的 `purl` 或 `wifiurl`；地址为空的档位必须丢弃。

#### Scenario: 有可用地址
- **WHEN** 某档位返回非空 purl
- **THEN** 该地址进入候选并 probe 校验

#### Scenario: 全部档位为空
- **WHEN** 所有档位地址都为空
- **THEN** 该首被丢弃；匿名态下整源可能返回空列表

### Requirement: 歌词必须解码 base64

歌词必须请求 `c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg` 并对返回内容做 base64 解码。

#### Scenario: 有歌词
- **WHEN** 接口返回 base64 歌词
- **THEN** `song.lyric` 为解码后的文本

### Requirement: 歌单解析必须走 qzone 歌单接口

`parse_playlist` 必须解析歌单 ID 并请求 `c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg` 取曲目。

#### Scenario: 歌单链接
- **WHEN** 传入 QQ 音乐歌单链接
- **THEN** 解析 ID 并取回曲目

### Requirement: 未移植的加密能力必须保持不实现

不得实现 QIMEI 上报（RSA + AES）与 musics.fcg 加密端点的 sign 签名；实现只覆盖匿名可用链路。

#### Scenario: 匿名运行
- **WHEN** 在无登录 cookie 的环境下搜索
- **THEN** 不因缺少加密签名而报错，按 vkey 是否为空决定结果

### Requirement: 构建过程必须并发且保序

歌曲构建并发度必须为 4，汇总后按原始索引排序。

#### Scenario: 并发构建
- **WHEN** 音源返回多条曲目
- **THEN** 以并发度 4 构建并保持原始顺序
