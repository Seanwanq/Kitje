# 拼音匹配有哪些 Rust 库可用？

> 调研工单：[Seanwanq/Kitje#5](https://github.com/Seanwanq/Kitje/issues/5)
> 调研日期：2026-12-14
> 本文只回答“有哪些库、各自怎么样”。具体的匹配规则留给后续决策工单“拼音匹配规则怎么定？”。

## 1. 问题

kitje 要能用拼音找到中文应用名，例如输入 `wx` 能找到“微信”。需要比较可用的 Rust crate 和数据源：

- 加进 release exe 后增加多少体积（目前 `kitje.exe` 为 6,223,872 字节，`lto = true`、`opt-level = 3`、`strip = true`）
- 每次按键匹配约 1,000 个应用名的速度
- 多音字处理
- 是否支持全拼、首字母、混合输入、模糊输入
- 许可证是否与 GPL-3.0 兼容
- 维护状态

另外还要看 PowerToys Run、Listary、uTools、Raycast 和 Everything 是怎么做拼音匹配的。

### kitje 目前的匹配方式

`src/everything.rs` 里的 `match_score(name, needle)` 按以下分档打分：完全相同 1000、前缀 800、单词前缀 600、英文单词首字母 550、包含 400、多个词都包含 250。应用列表来自 `src/apps.rs` 里 RwLock 保护的快照，`add_local()` 会对每个应用调用一次 `match_score(&app.lower, &needle)`。`match_score` 还用于 Everything 返回的文件名、`history.rs` 和 `plugins.rs`。

## 2. 测量方法

基准程序放在本分支的 [`research/pinyin-bench/`](pinyin-bench/)，是一次性代码，不属于 kitje。它沿用 kitje 的 release profile（`opt-level = 3`、`lto = true`、`codegen-units = 1`、`strip = true`、`panic = "abort"`），每次只用 cargo feature 打开一个库：

```
cargo build --release                           # 基线：只做小写子串匹配
cargo build --release --features use-pinyin     # pinyin 0.11 + 手写的匹配函数
cargo build --release --features use-ib         # ib-matcher 0.4.5（只开 std、pinyin、perf）
cargo build --release --features use-lumen      # lumenkit-match 0.1
cargo build --release --features use-pinyinpro  # pinyin_pro 3.29.4
```

- 数据：1,000 个名字，其中 497 个含中文。前 87 个是真实应用名（微信、企业微信、QQ音乐、记事本、重庆银行、长江证券、Visual Studio Code 等），其余是“系统助手 1”“Adobe Updater 1”这类合成名字。
- 查询：18 个查询，逐字符输入，每个前缀算一次按键，共 92 次按键。整套重复 200 轮，取平均耗时。每次按键都扫描全部 1,000 个名字（ib-matcher 还要在每次按键时重新构建一次 matcher）。
- 机器：AMD Ryzen 7 5700G，Windows 11，Rust 1.99.1。
- 体积增量 = 该变体的 exe 大小减去基线 exe 大小。这是在一个很小的程序上测的，加进 kitje 后实际增量可能略小，因为 std 和 memchr 等依赖 kitje 已经有了。

### 测量结果

| 变体 | exe 字节数 | 比基线增加 | 占 kitje 6.22 MB 的比例 | 每次按键耗时（1,000 个名字） | 建索引耗时 |
|---|---:|---:|---:|---:|---:|
| 基线（小写子串，不支持拼音） | 148,480 | — | — | ≈ 20 µs | 0.09 ms |
| `ib-matcher` 0.4.5 | 555,008 | **+406,528（≈ 397 KiB）** | +6.5% | ≈ 80–91 µs | 0.10–0.15 ms（`PinyinData::new`） |
| `pinyin` 0.11 + 手写匹配 | 649,728 | +501,248（≈ 490 KiB） | +8.1% | ≈ 45 µs | 0.8 ms |
| `lumenkit-match` 0.1 | 795,136 | +646,656（≈ 632 KiB） | +10.4% | ≈ 75 µs | 2.3 ms |
| `pinyin_pro` 3.29.4 | 1,037,824 | +889,344（≈ 869 KiB） | +14.3% | **≈ 4.3 ms** | 不预计算 |

在 1,000 个名字上，除 `pinyin_pro` 外，每次按键都不到 0.1 ms，远低于一帧的 16 ms。

### 各查询的命中情况（节选）

| 查询 | 基线 | pinyin + 手写 | ib-matcher | lumenkit-match | pinyin_pro |
|---|---|---|---|---|---|
| `wx` | 0 | 微信、企业微信 | 微信、企业微信 | 8 个（还命中“网络中心”“文档中心”，因为它按子序列模糊匹配） | 微信、企业微信 |
| `weixi`（音节没打完） | 0 | 2 | 2（需要设 `is_pattern_partial(true)`，否则为 0） | 2 | 2 |
| `微x`（汉字加拼音） | 0 | 2 | 2 | 2 | 2 |
| `cq` | 0 | 4 个：重庆银行，以及**命令提示符、长城精灵 1/2** | 重庆银行 | 25 | 重庆银行 |
| `zq` | 0 | 重庆银行、长江证券 | 重庆银行、长江证券 | 26 | 重庆银行、长江证券 |
| `chongqing` | 0 | 重庆银行 | 重庆银行 | 3 | 重庆银行 |
| `yinxing`（银行的错误读音） | 0 | 27 | 27 | 28 | 27 |
| `pinyi` | 0 | 微软拼音 | 微软拼音（需要 partial） | 微软拼音 | 微软拼音 |
| `vsc` | 0 | 0 | 0 | Visual Studio Code | 0 |

说明：

- `pinyin` 的 `cq` 误命中来自 pinyin-data 收录的生僻读音：“提”有 `chí`，“示”有 `qí`，“精”有 `qíng`。数据见 [pinyin-data 0.15.0 的 pinyin.txt](https://github.com/mozillazg/pinyin-data)，这几个字的条目是 `U+63D0: tí,dī,chí,shí,dǐ`、`U+793A: shì,qí,zhì,shí`、`U+7CBE: jīng,qíng,jìng`。ib-matcher 的数据里没有这些读音，所以没有误命中。
- 所有支持多音字的库都会让 `zq`（zhòng）和 `chongqing`（chóng）同时命中“重庆”，也会让 `yinxing` 命中“银行”。它们都只按单个字处理，不知道“重庆”里的“重”应该读 chóng。
- `vsc` 只有 lumenkit-match 能命中，因为它用的是 nucleo 的子序列模糊匹配。kitje 现有的“单词首字母 550 分”这一档已经能处理 `vsc`，与拼音无关。

## 3. 候选库

crates.io 和 GitHub 数据均取于 2026-12-14。

### 3.1 `ib-matcher`（附带 `ib-pinyin`）——推荐

- crates.io：[ib-matcher](https://crates.io/crates/ib-matcher) 0.4.5（2026-04-06）；[ib-pinyin](https://crates.io/crates/ib-pinyin) 0.3.1。从 0.3 起，ib-pinyin 只是依赖 `ib-matcher >=0.3, <0.5` 的一层薄封装。
- 仓库：[Chaoses-Ib/ib-matcher](https://github.com/Chaoses-Ib/ib-matcher)，85 star，最近一次提交 2026-12-08，3 个 open issue。仓库 README 列出的使用者有 [IbEverythingExt](https://github.com/Chaoses-Ib/IbEverythingExt)（Everything 的拼音搜索扩展，约 1,959 star）、资源管理器拼音搜索扩展和 bash-pinyin-completion-rs。
- 许可证：MIT。它的依赖 aho-corasick（Unlicense OR MIT）、bon、itertools、arraystring、bitflags（都是 MIT OR Apache-2.0）和 ib-unicode（MIT）也都是宽松许可证。
- 支持的拼音写法（见 README 和 [`PinyinNotation`](https://docs.rs/ib-matcher/0.4.5/ib_matcher/pinyin/index.html)）：简拼（首字母）、全拼、数字声调、Unicode 声调，以及智能ABC、拼音加加、微软、华宇、小鹤、自然码等双拼方案。多种写法可以在同一个查询里混用，默认是“简拼 + 全拼”。也支持 Unicode 辅助平面的汉字。
- 混合输入：一个查询里的每个字可以按字面、全拼或首字母任意一种方式匹配，所以 `weix`、`wxin`、`微x` 都能命中。
- 音节没打完：要设 [`IbMatcherBuilder::is_pattern_partial(true)`](https://docs.rs/ib-matcher/0.4.5/ib_matcher/matcher/struct.IbMatcherBuilder.html)（默认是 false），这样 `pinyi` 才能匹配“拼音”。实测不打开时，`weixi` 和 `pinyi` 都是 0 命中，所以边打字边搜时必须打开。
- 大小写：README 写明，小写字母既能匹配拼音也能匹配字面字母，大写字母只匹配字面字母；`PinyinMatchConfig::case_insensitive` 默认是 false。
- 匹配位置：`find()` 在任意位置找子串，返回 `Match { start, end, is_pattern_partial }`（字节偏移）；`test()` 只从开头匹配；另外还有 `starts_with`、`ends_with` 选项。可以据此映射到 kitje 现有的“前缀 / 包含”两档。
- 多音字：按单个字给出所有读音，没有词典。作者在 [issue #5](https://github.com/Chaoses-Ib/ib-matcher/issues/5) 里说，数据源是多个字典的混合，即他 fork 的 [Chaoses-Ib/pinyin-data](https://github.com/Chaoses-Ib/pinyin-data)（MIT），如果找到多音字频率表，可以去掉不常用的读音。实测没有出现 pinyin-data 那种生僻读音误命中。
- 模糊音（z/zh、n/l、in/ing）和错字容错：文档里没有提到，基准中也没有这种行为。
- 性能：README 只说 “Generally on par with the `regex` crate”，没有给出数字。实测每次按键约 80–90 µs（含每次按键重新构建 matcher）。
- 体积：只开 `std, pinyin, perf` 时 +397 KiB，是本次测的方案里最小的。默认 feature 是 `std, unicode, perf, romaji-compress-words`，其中 `unicode` 会带上大小写折叠表；本次没有测默认 feature 的体积，建议按上面的最小组合引入。

### 3.2 `pinyin`（mozillazg/rust-pinyin）

- crates.io：[pinyin](https://crates.io/crates/pinyin) 0.11.0（2026-01-01），下载量约 136 万。仓库 [mozillazg/rust-pinyin](https://github.com/mozillazg/rust-pinyin)：241 star，最近一次提交 2026-04-19，13 个 open issue。许可证 MIT。数据来自 [mozillazg/pinyin-data](https://github.com/mozillazg/pinyin-data)（MIT，0.15.0，约 41,923 个字，该仓库 2026-12-13 仍有提交）。
- 它只负责“汉字转拼音”，**不提供匹配功能**，全拼、首字母、混合输入、没打完的音节都要自己写（基准里写了一个约 40 行的递归匹配函数）。
- 多音字：feature `heteronym` 的 `to_pinyin_multi()` 会给出全部读音，包括生僻读音，于是有上文 `cq` 命中“命令提示符”的误报。不开 `heteronym` 时只取第一个读音，而“长”的第一个读音是 `zhǎng`，“长江”会被转成 zhangjiang。没有词语级消歧，[issue #56 “phrases dict”](https://github.com/mozillazg/rust-pinyin/issues/56) 仍未关闭。
- 体积 +490 KiB（只开 `plain`、`heteronym`），速度约 45 µs/按键，是测试中最快的，但匹配函数是自己写的。
- 适用场景：如果想完全自己控制匹配规则，可以把它当作数据源。

### 3.3 `lumenkit-match`

- crates.io：[lumenkit-match](https://crates.io/crates/lumenkit-match) 0.1.0（2026-10-04），只有一个版本，下载 85 次，MSRV 1.98。许可证 MIT OR Apache-2.0，但它依赖的 `nucleo-matcher` 是 MPL-2.0（MPL-2.0 与 GPL-3.0 兼容）。
- crate 元数据里的仓库地址 `github.com/plainote/vesper` 返回 404（2026-12-14），无法核对源码历史。
- 实现方式（见 crate 源码 `src/lib.rs`）：为每个名字生成几个键：原文、驼峰式全拼、首字母。多音字最多展开 16 种拼法（`MAX_SPELLINGS = 16`），然后用 nucleo 做 fzf 式的子序列模糊匹配并打分。
- 特点：模糊程度最高，`vsc` 也能命中，但 `wx` 会命中“网络中心”，`cq` 命中 25 个。它自带打分，与 kitje 的分档体系难以对齐。体积 +632 KiB。

### 3.4 `pinyin_pro`（pinyin-pro JS 库的 Rust 移植）

- crates.io：[pinyin_pro](https://crates.io/crates/pinyin_pro) 3.29.4（2026-09-13，只有一个版本）。仓库 [argsno/pinyin-pro-rust](https://github.com/argsno/pinyin-pro-rust)：1 star。许可证 MIT。
- 带分词和词语词典（`dict1_data.rs` 和 `patterns_data.rs` 合计约 1.1 MB 源码），转换时能按词消歧。但 `match_pinyin()` 匹配时仍用 `get_all_pinyin` 取全部读音，所以 `zq` 照样命中“重庆”。
- 体积 +869 KiB 最大；每次调用都要重新分配内存，没有预计算，约 4.3 ms/按键，比其他方案慢 50 倍左右。维护者和使用者都很少。不推荐。

### 3.5 其他（只看了元数据或源码，没有测）

- [`yuru-zh`](https://crates.io/crates/yuru-zh) 0.2.3（MIT OR Apache-2.0，MSRV 1.90）：fzf 风格模糊查找器 Yuru 的中文后端，依赖 `pinyin ^0.10` 和 `yuru-core`。多音字模式分 `None`、`Common`（加入常用的其他读音，有上限）和 `Phrase`（源码注释说目前退化为 Common）。它和 Yuru 的打分绑在一起，不适合单独嵌入 kitje。
- [`match-pinyin-with-hanzi`](https://crates.io/crates/match-pinyin-with-hanzi) 0.1.4（2024-01）：判断一句拼音是否对应一句汉字，是给学中文用的，不做前缀或首字母搜索。
- [`pinyin-converter`](https://crates.io/crates/pinyin-converter)：crate 本身 6.4 MB，带 clap 依赖，面向命令行。
- `inputx-pinyin`、`libpinyin`、`golia-pinyin`：都是输入法引擎（拼音转汉字），方向相反，不适用。
- `memory-indexer`、`seekstorm` 等：全文检索引擎，太重。

## 4. 对比表

| | ib-matcher | pinyin（+自写） | lumenkit-match | pinyin_pro |
|---|---|---|---|---|
| exe 增量（实测） | **+397 KiB** | +490 KiB | +632 KiB | +869 KiB |
| 每次按键 / 1,000 名（实测） | ≈ 85 µs | **≈ 45 µs** | ≈ 75 µs | ≈ 4.3 ms |
| 是否自带匹配器 | 是（返回 start、end） | 否，要自己写 | 是（返回分数） | 是（返回字下标） |
| 全拼 / 首字母 | ✔ / ✔ | 自己写 | ✔ / ✔ | ✔ / ✔ |
| 全拼和首字母混合、汉字和拼音混合 | ✔ | 自己写 | ✔ | ✔ |
| 音节没打完（pinyi→拼音） | ✔（要设 `is_pattern_partial`） | 自己写 | ✔ | ✔ |
| 双拼 | ✔（6 种方案） | ✘ | ✘ | ✘ |
| 模糊音、错字容错 | ✘ | ✘ | 子序列模糊 | 可选不连续匹配 |
| 多音字 | 单字全部读音，数据经过筛选 | 单字全部读音，含生僻读音，有误报 | 单字读音，最多 16 种组合 | 转换时按词消歧，匹配时用全部读音 |
| 许可证 | MIT | MIT | MIT/Apache-2.0（依赖含 MPL-2.0） | MIT |
| 与 GPL-3.0 兼容 | ✔ | ✔ | ✔ | ✔ |
| 维护状态 | 活跃（最近提交 2026-12-08，8 个版本） | 稳定但更新慢（最近提交 2026-04，16 个版本） | 新库，1 个版本，仓库 404 | 1 个版本，1 star |

许可证说明：MIT（Expat）、Apache-2.0 和 MPL-2.0 都在 FSF 的 [GPL 兼容许可证列表](https://www.gnu.org/licenses/license-list.html)里，可以并入 GPL-3.0-or-later 的 kitje。分发二进制时要保留这些库的版权和许可声明。

## 5. 其他启动器怎么做

### PowerToys Run（旧版启动器）

源码：[`Wox.Infrastructure/Alphabet.cs`](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/launcher/Wox.Infrastructure/Alphabet.cs)。

- 使用 `hyjiacan.pinyin4net`（MIT），用 `Pinyin4Net.GetPinyin(c, format)` 取每个字的**全部读音**，再做笛卡尔积（`PinyinCombination`）。源码注释是 “Because we don't have words dictionary, so we can only return all possibly pinyin combination”。
- 每种读音组合生成一个首字母串和一个全拼串，全部拼成一个长字符串，交给普通的模糊匹配器。结果以 JSON 缓存（`WoxJsonStorage<…>("Pinyin")`）。超过 40 个字符的字符串不做转换。
- 默认关闭。设置项 `use_pinyin` 在界面上的说明是 “Experimental: Use Pinyin on the search query. May not work for every plugin.”（见 [`Resources.resw`](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/settings-ui/Settings.UI/Strings/en-us/Resources.resw)）。

### PowerToys Command Palette（新版）

源码：[`PrecomputedFuzzyMatcherWithPinyin.cs`](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/cmdpal/Microsoft.CmdPal.Common/Text/PrecomputedFuzzyMatcherWithPinyin.cs)、[`PinyinFuzzyMatcherOptions.cs`](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/cmdpal/Microsoft.CmdPal.Common/Text/PinyinFuzzyMatcherOptions.cs)。

- 使用 `ToolGood.Words.Pinyin`（版本 3.1.0.3，Apache-2.0，见 [`Directory.Packages.props`](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/Directory.Packages.props)）。目标名只要含中文，就预先算一份 `WordsHelper.GetPinyin(input)`，只有**一种读音**，作为“第二目标”，然后用同一个模糊匹配器分别对原文和拼音打分。查询里的 `'`（输入法的音节分隔符）会被去掉。
- 开关有 `Off`、`AutoSimplifiedChineseUi`（默认：UI 语言是 zh-CN 或 zh-Hans 时自动开启）和 `On` 三种。
- 因为是子序列模糊匹配，`wx` 能匹配上 “weixin”。

### Flow Launcher（Wox 系，作参考）

源码：[`PinyinAlphabet.cs`](https://github.com/Flow-Launcher/Flow.Launcher/blob/dafec438df03255be62b8ce5a8722f77e2de27b5/Flow.Launcher.Infrastructure/PinyinAlphabet.cs)。也用 ToolGood，调用 `WordsHelper.GetPinyinList` 给每个字取一种读音，另带一份 `polyphonic_pinyin.json` 多音词覆盖表（设置项 `UsePolyphonicPhraseOverrides`），支持小鹤、自然码、微软等双拼方案。

### Everything

- Everything 1.5 alpha 内置了 `pinyin:` 搜索修饰符（见 [voidtools 论坛主题](https://www.voidtools.com/forum/viewtopic.php?p=72256)）：1.5.0.1320a 加入，当时只按首字母匹配；1.5.0.1384a 起默认使用全拼；1.5.0.1387a 加了 `pyj:`（简拼）和 `pyq:`（全拼）。作者 void 说同一次搜索 “can only support QuanPin or JianPin”，不能混用。查询里有通配符或非拉丁字符时，拼音匹配会关闭；1.5.0.1407a 起只在输入 a-z 时启用。论坛里没有说明多音字怎么处理。
- 第三方插件 [IbEverythingExt](https://github.com/Chaoses-Ib/IbEverythingExt) 用的就是 ib-matcher 和 ib-pinyin，支持简拼、全拼和双拼混用。
- 对 kitje 的影响：Everything 返回的文件结果走的是 Everything 自己的查询，kitje 的 `match_score` 只负责重新打分。所以 `wx` 能不能搜到中文**文件名**，取决于 Everything 这一侧有没有打开拼音。

### uTools

闭源。官方开发文档的 [plugin.json 页面](https://www.u-tools.cn/docs/developer/information/plugin-json.html)说明，中文功能指令会自动支持拼音和拼音首字母搜索，开发者不需要额外配置。（该页面用自动抓取时返回 404，这句来自搜索引擎的摘要，没有直接核对原文。）内部算法没有公开。

### Listary

闭源。官方文档 [Launch apps](https://help.listary.com/launch-apps) 只说用了 “fuzzy matching and a smart algorithm”，中文版文档也没有提到拼音。ib-matcher 的 README 把 Listary 列为支持简拼和全拼的对比对象，但这是第三方说法，不是 Listary 的官方文档。

### Raycast

在官方 [changelog](https://www.raycast.com/changelog) 里没有找到“按拼音搜索应用名”的条目。能找到的只有本地化应用名可搜索、用英文名搜应用，以及修复拼音输入法提交文本被丢弃等问题。结论：**没有找到 Raycast 支持拼音匹配的一手证据**。

## 6. 推荐

**推荐 `ib-matcher`，只开 `default-features = false, features = ["std", "pinyin", "perf"]`。** 理由：

1. 体积增量在测过的方案里最小（约 +397 KiB，kitje 约 +6.5%）。
2. 自带匹配器，开箱即支持全拼、首字母、两者混合、汉字和拼音混合、没打完的音节和双拼；返回 start、end 区间，可以映射到 kitje 现有的前缀和包含分档，也能用来高亮。
3. 多音字数据经过筛选，基准中没有 pinyin-data 那样的生僻读音误报。
4. MIT 许可证，依赖也都是宽松许可证，与 GPL-3.0 兼容；仍在活跃维护，并在 IbEverythingExt 这类较大的项目里长期使用。
5. 每次按键约 85 µs / 1,000 个名字，对 kitje 足够快。

备选：如果后续决定匹配规则要完全由 kitje 自己控制（例如只允许首字母、自己定义多音字白名单），可以用 `pinyin` crate 作数据源再自己写匹配（更快，约 45 µs），代价是体积更大（+490 KiB）、生僻读音会误报，匹配代码要自己维护。

接入时要注意（技术上的事实，不是规则决定）：

- 必须设 `is_pattern_partial(true)`，否则边打字边搜时 `weixi` 这类中间状态会是 0 命中。
- `PinyinData` 应只初始化一次并共享（约 0.1 ms）。`IbMatcher` 应在每次查询时构建一次，而不是在 `match_score` 里对每个名字构建一次。这意味着 `match_score(name, needle)` 的签名要相应调整，或者另加一条拼音路径。
- 默认情况下，大写字母只匹配字面字母。kitje 先把 needle 转成小写，所以影响不大，但要知道有这一点。

## 7. 留给“拼音匹配规则怎么定？”的开放问题

1. **分档**：拼音命中放在哪一档？例如 `weixin` 全拼前缀命中“微信”，`wx` 首字母命中“微信”，是否要和英文的前缀 800 分、首字母 550 分同档，还是单独设一档（比如比英文同类低一点）？
2. **匹配位置**：只允许从名字开头匹配（`starts_with`/`test`），还是允许在任意位置（`find`，例如 `xin` 命中“企业微信”）？如果都允许，各给多少分？
3. **多音字**：接受所有读音（`zq`、`chongqing` 都能命中“重庆”，`yinxing` 能命中“银行”），还是需要白名单或词语覆盖表（像 Flow Launcher 的 `polyphonic_pinyin.json`）？读错音的命中要不要降分？
4. **混合输入**：是否允许全拼和首字母混用（`weix`、`wxin`），以及汉字和拼音混用（`微x`）？
5. **没打完的音节**：是否接受 `pinyi`→“拼音”（技术上必须打开才能边打边出结果）？没打完的命中是否降分（`Match::is_pattern_partial()` 可用于区分）？
6. **空格和分隔符**：`wei xin` 是去掉空格后整体匹配，还是按 kitje 现有方式拆成多个词分别匹配？是否像 CmdPal 一样去掉 `'`？
7. **双拼和模糊音**：要不要支持双拼（ib-matcher 支持，需要设置项选择方案）？要不要支持 z/zh、n/l 这类模糊音（现有库都不支持，需要自己实现）？
8. **开关**：始终开启、做成设置项，还是像 CmdPal 那样按 UI 语言自动开启？英文用户会不会因为拼音误命中而受到干扰（例如 `cmd` 这类短查询命中中文名字）？
9. **适用范围**：只用于应用列表，还是也用于窗口标题（`plugins.rs`）、历史文件（`history.rs`）和 Everything 返回的文件名？Everything 那边是否要配合使用 `pinyin:` 或 `pyj:` 修饰符，还是交给用户自己在 Everything 里设置？
10. **繁体中文**：繁体应用名要不要也支持（ib-matcher 的数据按字收录，是否覆盖常见繁体字待验证）？
11. **体积预算**：+400 KiB（约 +6.5%）是否可以接受？
12. **高亮**：是否要高亮拼音命中的汉字（ib-matcher 的 `find` 能给出字节区间）？

## 8. 本次没有验证的内容

- 没有把 ib-matcher 接进 kitje 本体实测体积，只用了一个小程序测增量。
- uTools 文档原文没有直接打开（抓取返回 404）；Listary 和 Raycast 的内部实现没有公开资料。
- ib-matcher 对繁体字和生僻字的覆盖率、数据来源的完整清单，只看了作者在 issue 里的说明。
- Windows 自带的反向转换接口（例如微软拼音输入法的 `IFELanguage`）理论上可以把汉字转成拼音而不增加体积，但它依赖系统装了对应的输入法，本次没有调研。
