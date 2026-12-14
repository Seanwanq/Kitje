# 研究：开源项目有哪些免费或便宜的代码签名途径？

- 对应 issue：Seanwanq/Kitje#3
- 资料收集日期：2026-12-14（下文所有价格、条件都是这一天在官方页面上看到的）
- 本文只整理事实，不做决定。分发形式由决策 ticket「1.0 用什么形式分发？」决定。

## 问题

从 GitHub Releases 下载的未签名 `kitje.exe` 会触发 SmartScreen 警告（"Windows 已保护你的电脑"，要点"更多信息 → 仍要运行"）。kitje 是个人维护的 GPL-3.0 开源项目，维护者住在荷兰。2026 年底，有哪些免费或便宜的签名途径？每条途径的费用、资格、配置工作量、能否在 GitHub Actions 里自动签名、对 SmartScreen 有什么效果？同类小型开源 Windows 工具都怎么做？

## 先说清 SmartScreen 现在怎么判断（决定了下面所有选项的价值）

来源：Microsoft Learn《SmartScreen reputation for Windows app developers》（页面更新于 2026-08-17）<https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation>

- SmartScreen 看两个信号：**发布者（证书）信誉** 和 **文件哈希信誉**。
- 未签名的文件：每个新版本都从零信誉开始，信誉不能从旧版本继承。
- 用同一个可信证书签名：证书信誉可以积累，之后用同一身份签的新版本**可能**不再弹警告。
- 新签名的文件在积累信誉之前**仍然会弹警告**，只是会显示已验证的发布者名。微软原话：没有固定阈值，"can take several weeks and hundreds of clean installs from a wide audience"。
- **EV 证书不再绕过 SmartScreen**。原文："EV certificates no longer bypass SmartScreen … Paying a premium for EV solely to avoid SmartScreen warnings is no longer justified." 另一篇微软文档写明这一行为 "was removed in 2024"（<https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options>，更新于 2026-11-10）。
- **自签名证书 = 等同未签名**（表格原文 "Same behavior as no signature"）。
- **从 Microsoft Store 安装的应用永远不会遇到 SmartScreen 下载警告**（MSIX 由微软重新签名）。
- 不存在手动提交文件以获得消费者端 SmartScreen 信誉的途径，信誉只能靠下载量自然积累。
- **Windows 11 的智能应用控制（Smart App Control）**：开启时会直接**阻止**没有正面信誉的未签名文件运行，不是弹窗让你点"仍要运行"，而且对所有可执行文件生效，不只是从网上下载的文件。所以对 kitje 这种单 exe 来说，签名不只是为了少弹一次窗。实际案例：Flow Launcher 2.1.0 因为 Program 插件 DLL 未签名，在开启了智能应用控制的机器上无法启动（<https://github.com/Flow-Launcher/Flow.Launcher/issues/4324>）。

结论：**除了 Store，没有任何证书能让新版本"第一天就零警告"**。签名的价值在于：显示真实发布者，让信誉跨版本积累，并且能通过智能应用控制。

## 各途径的发现

### 1. SignPath Foundation（开源免费）

来源：SignPath Foundation 条款 <https://signpath.org/terms>（页面标注为 **Draft**，无版本号和日期）；首页 <https://signpath.org/>；项目列表 <https://signpath.org/projects>；GitHub 集成文档 <https://docs.signpath.io/trusted-build-systems/github>；微软代码签名选项页（同上）。

- **费用**：免费。
- **证书主体**：证书颁发给 **SignPath Foundation**，不是项目作者本人。条款说基金会是 "the publisher of the OSS project"，项目不能拿到自己名下的证书。所以用户看到的发布者是 "SignPath Foundation"。微软文档称其为 "OV-level certificate signing"。私钥保存在 SignPath 的 HSM 里。
- **资格条件**（摘自 terms）：
  - 必须使用 OSI 认可的开源许可证，任何组件都不能有商业双重许可。kitje 是 GPL-3.0-or-later，满足。
  - 不得包含任何专有（非开源）组件，系统库除外。
  - 项目必须仍在积极维护，而且**必须已经以待签名的形式发布过**（也就是说要先有一次未签名的 Release）。
  - 下载页或应用商店页面要写明软件的功能。
  - 不得含恶意软件或 PUP，不得有扫描、利用漏洞或绕过安全措施的功能。
  - 二进制必须能以"可验证的方式"从源码构建出来。构建脚本和 CI 配置也算源码。只能签自己源码构建出来的二进制。
  - **每个 release 的签名请求都要人工批准**。团队角色分为 Authors、Reviewers、Approvers。
  - 所有团队成员在 SignPath 和 GitHub 上都必须开启 **MFA**。
  - 签名元数据里的产品名必须是项目名，各文件的产品版本必须一致。
  - 首页和下载页要有 "Code signing policy" 章节或链接，写上 "Free code signing provided by SignPath.io, certificate by SignPath Foundation" 和团队角色说明。
  - 必须有**隐私政策**，或者声明"除非用户要求，否则不向其他联网系统传输信息"。如果会把数据传给未列明的系统，必须有隐私政策、安装时展示、并提供关闭选项。对 kitje 来说：词典会把文本发给 dict.youdao.com，汇率会从 open.er-api.com 下载，README 已说明这两项都可以关闭，但还需要一份正式的隐私政策。
  - 可安装的软件必须提供卸载。
  - 基金会"没有义务接受任何项目"，也没有独立仲裁机制。违规时可以暂停服务或吊销证书。
- **GitHub Actions**：支持，而且是主推方式。使用 `signpath/github-action-submit-signing-request`，未签名产物先用 `actions/upload-artifact`（v4 及以上）上传，SignPath 通过 GitHub 提供的 origin metadata 验证来源。开源项目要求签名请求之前的所有 job 都跑在 **GitHub 托管 runner** 上。批准后，签好的产物可以由 workflow 取回并上传到 Release。
- **SmartScreen**：属于 OV 级别，所以照样要积累信誉。官方页面没有说明所有开源项目是否共用同一张基金会证书，所以 kitje 是否能"蹭到"基金会已有的发布者信誉，**未核实**（见待决问题）。
- **配置工作量**：中等。要申请、等审核（官方没有给出审核时长）、写签名政策和隐私政策页面、配置 GitHub workflow，每次发版还要人工点一次批准。
- **同类项目**：signpath.org/projects 上能看到的 Windows 桌面工具包括 Flameshot、Git Extensions、Ditto、Espanso、**Wox**（启动器）、**ZeroLaunch-rs**（Rust 写的启动器）、EverythingToolbar、Rainmeter、Playnite、HeidiSQL、NVDA、Open-Shell、Stellarium、Mumble 等（2026-12-14 查看）。

### 2. Azure Artifact Signing（原 Trusted Signing）

来源：Artifact Signing 快速入门 <https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart>（更新于 2026-11-20）；FAQ <https://learn.microsoft.com/en-us/azure/artifact-signing/faq>（更新于 2026-11-20）；签名集成 <https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations>（更新于 2026-08-03）；定价页 <https://azure.microsoft.com/en-us/pricing/details/artifact-signing/>，具体数字取自 Azure Retail Prices API <https://prices.azure.com/api/retail/prices?$filter=contains(productName,'Signing')>（serviceName 仍为 "Trusted Signing"，effectiveStartDate 2024-06-01）。

- **价格**（2026-12-14）：
  - Basic：**9.99 美元/月**，含 5,000 次签名，每种证书配置各 1 个。
  - Premium：99.99 美元/月，含 100,000 次签名。
  - 超额：0.005 美元/次。
  - 计费不按比例折算，创建账户就按整月收费。
  - **不支持免费、试用或赞助订阅**，必须是付费的 Azure 订阅（例如 pay-as-you-go）。
- **按国家的资格**（快速入门原文）："Public Trust certificates are available to organizations in the United States, Canada, the European Union, the United Kingdom, Australia, New Zealand, Japan, South Korea, Singapore, Switzerland, Norway, and Israel. **Individual developers must be located in the United States or Canada.**"
  - 微软《code signing options》页面（2026-11-10）写的组织可用地区更少（美国、加拿大、欧盟、英国），但个人同样只限美国和加拿大。
  - **结论：维护者以荷兰个人身份不符合资格。** 只能以组织身份申请（荷兰在欧盟内）。组织验证需要"legal business entity"、商业标识号、该实体域名下的邮箱、官网等。荷兰的 eenmanszaak（个体户，在 KvK 登记）能不能通过，微软文档没有说明，**未核实**。
- **身份验证**：
  - 个人验证（仅美加）：通过 Microsoft Entra Verified ID 和第三方 AU10TIX，上传政府签发的证件，可能还要地址证明（水电账单或银行对账单）。Azure 账单账户必须是 Individual 类型，姓名和地址要与证件一致。证书上会显示城市、省州和国家。
  - 组织验证：除公司文件外，代表人也要完成上述个人验证。处理时间"1 to 30 business days"，最多 3 次补材料机会。
  - 证书 CN/O 不能自定义，必须是验证过的法定名称。
- **证书**：有效期只有 3 天，自动续发，必须加时间戳。**不发 EV 证书**，也没有计划发。私钥符合 FIPS 140-3 Level 3，不会交给用户。
- **GitHub Actions**：官方 action `azure/artifact-signing-action`（<https://github.com/azure/artifact-signing-action>），也可以用 SignTool 加 dlib。认证走 Azure.Identity（DefaultAzureCredential，可用服务主体或联合凭据）。
- **SmartScreen**：与 OV 相同，要积累信誉。微软说只要用一致的发布者身份连续签名，信誉就能积累，后续版本可以继承。

### 3. Certum 开源代码签名证书（Open Source Code Signing）

来源：Certum 商店 <https://shop.certum.eu/code-signing.html>、<https://shop.certum.eu/open-source-code-signing-on-simplysign.html>、<https://shop.certum.eu/open-source-code-signing.html>；产品比较 <https://www.certum.eu/en/cert_offer_code_signing/>；所需材料 <https://support.certum.eu/en/code-signing-required-documents/>。

- **价格**（2026-12-14，商店页面上 gross 和 net 显示相同，增值税怎么算页面没写清楚）：
  - Open Source Code Signing **in the Cloud（SimplySign）：49 欧元**
  - Open Source Code Signing - set（智能卡加读卡器）：69 欧元
  - Open Source Code Signing - code：25 欧元（页面没说明是否用于续期或已有读卡器的情况）
- **有效期**：1 年。另外，CA/B 论坛 CSC-31 投票规定，自 2026-03-01 起所有公开信任的代码签名证书最长 460 天（<https://cabforum.org/2025/11/17/ballot-csc-31-maximum-validity-reduction>）。
- **资格**：自然人，面向开源项目。必须提供"正在进行的开源项目"的网址，项目必须公开，并且能清楚看出申请人与项目的关系。Certum 根据公开信息识别不出项目的话，就不发证。身份验证可选自动验证、现场、公证或上传证件照片，另外需要一份以申请人名义开具的水电账单。
- **证书主体**：自然人信息加上 "Open Source Developer" 前缀，也就是**维护者的真实姓名会出现在证书上**。
- **密钥存储**：云版存放在 SimplySign 云 HSM（FIPS 140-2 Level 3 或 CC EAL4+），每月最多 5,000 次签名。卡版是 cryptoCertum 3.7 智能卡。
- **GitHub Actions**：Certum 官方**没有**无头 CI 方案。SimplySign 需要手机 TOTP，通常靠桌面客户端。社区有非官方 Rust CLI `ssign`（<https://docs.rs/ssign>，声明与 Certum 无关），它把账户邮箱和 TOTP 种子存进 GitHub Secrets 来实现自动签名，作者称已在 CI 中验证过 Authenticode 签名。风险是 TOTP 种子成了长期秘密，而且依赖第三方工具。
- **SmartScreen**：OV 级别（个人），需要积累信誉。证书每年更换一次，更换后信誉能否延续，官方没有明确说明（SignPath 的知识库说续期的 OV 证书不继承信誉，但这只是第三方说法）。

### 4. 标准 OV / EV 证书

**2023 年起的硬件要求**：CA/B 论坛代码签名基线要求（CSBR）规定，自 **2023-06-01** 起，OV 证书的订户私钥也必须在合格的硬件加密模块里生成、保存和使用（第 6.2.7.4 节）。可以是 USB 令牌、TPM、HSM，或 CA 提供的云签名服务（云端 HSM 须达到 FIPS 140-2 Level 3 或 CC EAL4+）。来源：<https://cabforum.org/working-groups/code-signing/requirements/>。微软文档也写道："As of June 2023 … private keys for OV certificates [must] be stored on a hardware security module (HSM) or hardware token"。所以**不能再把 .pfx 直接放进 GitHub Secrets**，CI 自动签名只能走云 HSM 服务（通常另外收费）或自托管 runner 加物理令牌。

**价格**（2026-12-14，各家官网）：

| 供应商 | 产品 | 价格 | 备注 |
| --- | --- | --- | --- |
| Certum | Standard Code Signing（个人或公司均可申请） | 卡版 €169 起；云版 €209 起；电子码 €139 起 | Certum FAQ 说 OV 证书 "can also be issued to individuals" |
| Certum | EV Code Signing | 卡版 €359 起；云版 €379 起 | |
| SSL.com | OV Code Signing | $129/年（1 年），多年期最低 $96.75/年 | 只发给组织，个人要买 IV 证书（IV 价格页 404，未取得）；YubiKey 令牌另加 $379 |
| SSL.com | eSigner 云签名（IV/OV） | Tier 1：$20/月或 $180/年，每月 20 次签名，超出 $1/次 | 适合 GitHub Actions；页面更新于 2026-12-11 |
| SSL.com | EV Code Signing | $349/年（1 年）到 $149/年（5 年） | eSigner EV 订阅 $100/月起 |
| DigiCert | Code Signing（页面没标 OV/EV） | 页面显示 "$44/月"、"$62/月"，按 12 个月自动续订 | 页面上的月价与年总价对不上，以下单页为准 |
| Sectigo（直销） | Code Signing | 五年期最低 "$536.25 per year" 起 | 每年寄一个新令牌 |

微软文档给出的行业大致区间：OV 每年 $150–300，EV 每年 $400 以上。

- **个人资格**：OV/IV 可以给个人（Certum、SSL.com IV）。EV 通常要求注册实体。SSL.com 另有面向个体经营者的 "Sole Proprietor EV"，价格未取得。
- **SmartScreen**：OV 和 EV **都要积累信誉**，EV 自 2024 年起不再即时获得信誉（见上文）。
- **GitHub Actions**：可以，前提是 CA 提供云签名（SSL.com eSigner、Certum SimplySign 加第三方工具、DigiCert KeyLocker 等），或者用自托管 runner 插物理令牌。

### 5. 自签名

- 微软文档：自签名证书的 SmartScreen 表现 "Same behavior as no signature"。如果用户没有手动把证书装进受信任根，就会"阻止公共用户安装"。只适合开发测试，或者企业内部用 Intune/组策略下发根证书的场景（<https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options>）。
- 自签名的 MSIX 在普通用户机器上直接装不上，必须先手动信任证书。
- 实际案例：Notepad++ 的 DigiCert 证书在 2025-05 过期后，v8.8.3 改用自建根 CA 签名，要求用户手动把根证书导入"受信任的根证书颁发机构"（<https://notepad-plus-plus.org/news/v883-self-signed-certificate/>）。随后有用户报告 v8.8.3 被 Defender ASR 规则拦截（<https://github.com/notepad-plus-plus/notepad-plus-plus/issues/16809>）。v8.8.7（2025-10-20）改用 GlobalSign 证书，三年 **647 欧元**，作者为此**在居住国注册了一个以项目名命名的非营利组织**（<https://notepad-plus-plus.org/news/v887-released/>）。v8.9 起不再使用自签名证书。
- **结论：对 SmartScreen 没有任何帮助**。唯一的用途是让懂行的用户自己核对文件来源，而这用发布 SHA-256 校验值也能做到。

### 6. Microsoft Store / MSIX

来源：开发者账户 <https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account>（更新于 2026-10-29）；Windows 开发者博客 2025-09-10 <https://blogs.windows.com/windowsdeveloper/2025/09/10/free-developer-registration-for-individual-developers-on-microsoft-store/>；MSI/EXE 提交要求 <https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msi/app-package-requirements>（更新于 2026-08-24）；Store CLI <https://learn.microsoft.com/en-us/windows/apps/publish/msstore-dev-cli/overview>（更新于 2026-10-06）；MSIX 运行机制 <https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes>（更新于 2026-10-12）。

- **费用**：个人开发者账户**免费**，必须从 <https://storedeveloper.microsoft.com> 进入新流程，其他入口可能仍显示旧的收费流程。需要用政府证件加自拍做身份验证。个人账户的定位是"非用于业务、贸易或职业"的独立开发者和业余项目，以个人名义发布。
- **签名**：
  - 提交 **MSIX**：微软在认证后**重新签名**，开发者完全不需要证书。
  - 提交 **MSI/EXE**：微软**不会**重签，安装程序和其中所有 PE 文件都必须用受信任根计划内 CA 的证书签名，不接受自签名。所以 **Store 能"免证书"的前提是打包成 MSIX**。
- **SmartScreen**：从 Store 安装的应用没有任何 SmartScreen 警告（"Store-distributed apps are signed by a Microsoft certificate and are never subject to SmartScreen download warnings"）。注意这只对通过 Store 安装的情况成立。GitHub Releases 上的独立 exe 照样没签名。
- **GitHub Actions**：Microsoft Store Developer CLI（`msstore`，仍是 preview）支持在 CI 中提交和发布更新，但**第一次发布必须在 Partner Center 网页里完成**。CLI 用 Entra ID 认证，所以 Partner Center 账户要关联一个 Entra 租户。目前只支持免费产品的更新。
- **对 kitje 的技术影响（未实测，只列文档事实）**：
  - 虚拟化的打包桌面应用在 `AppData` 下**新建**的文件会被重定向到按用户、按包的私有位置，卸载时一起删除。这会影响 README 里"手动编辑 `%APPDATA%\kitje\config.toml`"的说法。
  - `HKCU` 写入是写时复制，会影响"开机启动"注册表项的做法，MSIX 要改用 StartupTask 扩展。
  - "再次运行 `kitje.exe` 打开启动器"需要 App Execution Alias。
  - 是否改用 full trust 且不虚拟化的配置，属于实现层面的选择。
- **配置工作量**：中到高。账户本身容易注册，工作量主要在 MSIX 打包、改造上面这些行为，以及通过 Store 认证。kitje 会执行关机、管理员运行、控制台命令等操作，能否顺利过审，**未核实**。

## 对比表

价格均为 2026-12-14 查到的数字。

| 途径 | 年费用 | 荷兰个人能否申请 | 证书上的名字 | 配置工作量 | GitHub Actions 自动签名 | SmartScreen 效果 |
| --- | --- | --- | --- | --- | --- | --- |
| SignPath Foundation | 0 | 能（需审核，不保证通过） | SignPath Foundation | 中：申请、政策页、隐私政策、workflow、每版人工批准 | ✅ 官方 action，需 GitHub 托管 runner | OV 级别，需积累信誉；能否共享基金会信誉未核实 |
| Azure Artifact Signing | 约 $120（$9.99/月），另需付费 Azure 订阅 | ❌ 个人仅限美加；须以组织身份（法人或注册企业）申请 | 验证过的法定名称 | 中：Azure 订阅、身份验证（1–30 个工作日）、action | ✅ 官方 `azure/artifact-signing-action` | 同 OV，需积累信誉 |
| Certum Open Source（云） | €49 | ✅ | "Open Source Developer" + 真实姓名 | 低到中：证件加水电账单 | ⚠️ 仅能用非官方工具 `ssign`（存 TOTP 种子） | OV 级别，需积累信誉；每年换证 |
| Certum Open Source（卡） | €69（含读卡器） | ✅ | 同上 | 中：要寄送硬件 | ❌ 除非自托管 runner 插卡 | 同上 |
| 标准 OV/IV | 约 €139–209（Certum）；$129 加 $180 eSigner（SSL.com） | ✅（IV/OV 可发给个人） | 真实姓名或公司名 | 中 | ✅ 需云签名订阅 | 需积累信誉 |
| EV | 约 €329–379（Certum）；$349/年起（SSL.com） | ❌ 通常要求注册实体 | 公司名 | 高 | ✅ 需云签名订阅（更贵） | **与 OV 相同**，2024 年起不再即时获得信誉 |
| 自签名 | 0 | — | 自定义 | 低 | ✅ | ❌ 等同未签名；MSIX 无法安装 |
| Microsoft Store（MSIX） | 0（个人账户免费） | ✅（需证件加自拍验证） | 微软重签，商店页面显示个人名 | 中到高：MSIX 改造加 Store 认证 | ✅ `msstore` CLI（首发需手动） | ✅ 通过 Store 安装时完全没有警告 |
| 不签名（现状） | 0 | — | — | 无 | — | ❌ 每个新版本都从零开始；开启智能应用控制时直接被阻止 |

## 同类小型开源 Windows 工具的做法（2026-12-14 抽样）

- **走 SignPath Foundation**：Flameshot、Git Extensions、Ditto、Espanso、Wox、ZeroLaunch-rs、EverythingToolbar、Rainmeter、Playnite、HeidiSQL、NVDA、Open-Shell 等（<https://signpath.org/projects>）。其中 Wox 和 ZeroLaunch-rs 是同类启动器，ZeroLaunch-rs 也是 Rust 写的。
- **注册组织后买商业证书**：Notepad++，GlobalSign，三年 €647，为此注册了非营利组织，中间经历过一段自签名期（见上文）。
- **不签名**：Flow Launcher 至少部分 DLL 未签名，在开启智能应用控制的机器上导致无法启动（issue #4324）。
- PowerToys 是微软官方项目，不具参考性。

## 推荐路线（供决策 ticket 参考，不是最终决定）

1. **首选：申请 SignPath Foundation。** 免费，无需硬件，GitHub Actions 原生支持，同类启动器（Wox、ZeroLaunch-rs）已经在用。前置工作：
   - 先发一个未签名的 Release（条款要求"已经以待签名的形式发布过"）。
   - README 或发布页加上 "Code signing policy" 章节和隐私政策，写明 Youdao 和 open.er-api.com 两处网络请求，以及关闭方法。
   - GitHub 和 SignPath 都开启 MFA。
   - 发布 workflow 全部跑在 GitHub 托管 runner 上。
   - 接受每次发版人工批准一次，并接受发布者显示为 "SignPath Foundation"。
2. **并行考虑：Microsoft Store（MSIX）**，作为普通用户"零警告"的安装渠道。这是唯一能彻底避免 SmartScreen 的方式，而且免费。但需要评估 MSIX 对配置文件路径、开机启动、命令行别名的影响，以及能否过审。这一点属于分发形式的决策范围。
3. **后备：SignPath 拒绝或审核太慢时，买 Certum Open Source 云证书（€49/年）。** 代价是证书上会出现真实姓名，每年续期，CI 只能靠非官方的 `ssign` 工具加 TOTP 种子。
4. **不推荐**：
   - Azure Artifact Signing：荷兰个人不符合资格，除非先注册企业。
   - EV：花钱多，对 SmartScreen 已经没有额外好处。
   - 自签名：对 SmartScreen 没有帮助。

无论选哪条路，都要做好心理准备：**新发布的签名版本在积累足够下载量之前仍会弹 SmartScreen**（Store 除外）。

## 待人类决定或核实的问题

1. 能否接受发布者显示为 "SignPath Foundation" 而不是自己的名字？反过来，能否接受自己的真实姓名出现在证书上（Certum、Artifact Signing、OV）？
2. SignPath Foundation 是所有项目共用一张证书（从而共享发布者信誉），还是每个项目单独一张？官方页面没有写明。可以下载一个已签名项目的 Release（比如 Flameshot），查看签名详情来核实。
3. kitje 会把 Everything SDK 的 C 源码编进 exe（通过 `everything-sdk-sys`），运行时还依赖 voidtools 的 Everything（闭源免费软件，不随 kitje 分发）。这是否符合 SignPath "不得包含专有组件"的条款？Everything SDK 源码的许可证本次没有查到，需要核实，必要时直接问 SignPath。
4. SignPath 条款写了 Authors、Reviewers、Approvers 三种角色，一个人兼任全部角色是否可以？条款没有明说。
5. 是否愿意为 Azure Artifact Signing 或 EV 在 KvK 注册企业（eenmanszaak）？eenmanszaak 是否算 Artifact Signing 认可的"legal business entity"未核实，注册本身的税务和行政影响也需要另行评估。
6. 1.0 是否要上 Microsoft Store（MSIX）？如果上，配置文件路径、开机启动、`kitje.exe --reload` 这类命令行用法要怎么适配？这些交给分发决策 ticket。
7. 预算上限：€0（SignPath 或 Store）、约 €50/年（Certum OSS）、还是约 €120/年以上（Artifact Signing 或 OV）？
8. 要签哪些文件：只签 `kitje.exe`，还是也做安装包（安装包同样要签）？这同样取决于分发形式。
