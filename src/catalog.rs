//! The system commands and Windows settings pages kitje can find, with their names in every
//! interface language. Each name is the one Windows 11 itself shows in that language, so a
//! word the user sees in Windows is a word they can type here. All three names always match,
//! whatever the interface language; the title shows the one for the interface language.

use crate::i18n::{self, Lang};
use crate::item::{Action, SysCmd, Tint, glyph};

#[derive(Debug)]
pub struct Names {
    pub zh: &'static str,
    pub en: &'static str,
    pub nl: &'static str,
}

impl Names {
    /// The name in the interface language.
    pub fn title(&self) -> &'static str {
        match i18n::current() {
            Lang::Zh => self.zh,
            Lang::En => self.en,
            Lang::Nl => self.nl,
        }
    }

    pub fn all(&self) -> [&'static str; 3] {
        [self.zh, self.en, self.nl]
    }
}

const fn n(zh: &'static str, en: &'static str, nl: &'static str) -> Names {
    Names { zh, en, nl }
}

pub struct Command {
    pub cmd: SysCmd,
    pub names: Names,
    /// Key of the subtitle text.
    pub desc: &'static str,
    pub glyph: char,
    pub tint: Tint,
    /// More words that find it, in any language.
    pub keywords: &'static [&'static str],
}

const fn cmd(cmd: SysCmd, names: Names, desc: &'static str, glyph: char, tint: Tint, keywords: &'static [&'static str]) -> Command {
    Command { cmd, names, desc, glyph, tint, keywords }
}

const SYS: &str = "commands.system";
const CONFIRM: &str = "commands.system_confirm";

pub const SYSTEM: &[Command] = &[
    cmd(SysCmd::Lock, n("锁定", "Lock", "Vergrendelen"), SYS, glyph::LOCK, Tint::Orange, &["锁定电脑", "锁屏", "lock screen", "scherm vergrendelen"]),
    cmd(SysCmd::Sleep, n("睡眠", "Sleep", "Slaapstand"), SYS, glyph::SLEEP, Tint::Purple, &["suspend"]),
    cmd(SysCmd::Hibernate, n("休眠", "Hibernate", "Sluimerstand"), CONFIRM, glyph::MOON, Tint::Purple, &[]),
    cmd(SysCmd::Shutdown, n("关机", "Shut down", "Afsluiten"), CONFIRM, glyph::POWER, Tint::Red, &["shutdown", "power off", "uitschakelen"]),
    cmd(SysCmd::Restart, n("重启", "Restart", "Opnieuw opstarten"), CONFIRM, glyph::RESTART, Tint::Orange, &["重新启动", "reboot", "herstarten"]),
    cmd(SysCmd::SignOut, n("注销", "Sign out", "Afmelden"), CONFIRM, glyph::SIGN_OUT, Tint::Gray, &["退出登录", "登出", "log off", "logout", "log out", "uitloggen"]),
    cmd(SysCmd::EmptyRecycleBin, n("清空回收站", "Empty Recycle Bin", "Prullenbak leegmaken"), SYS, glyph::DELETE, Tint::Red, &["empty trash", "recycle bin"]),
];

/// Opens the Recycle Bin.
pub const RECYCLE_BIN: Names = n("回收站", "Recycle Bin", "Prullenbak");
pub const RECYCLE_BIN_KEYWORDS: &[&str] = &["trash"];

pub const KITJE: &[Command] = &[
    cmd(SysCmd::KitjeSettings, n("kitje 设置", "kitje settings", "kitje-instellingen"), "commands.kitje_settings_desc", glyph::SETTINGS, Tint::Accent, &["kitje", "preferences", "偏好设置", "voorkeuren"]),
    cmd(SysCmd::KitjeReload, n("重新加载 kitje 设置", "Reload kitje settings", "kitje-instellingen opnieuw laden"), "commands.kitje", glyph::RELOAD, Tint::Accent, &["重新加载", "reload kitje", "kitje reload"]),
    cmd(SysCmd::KitjeQuit, n("退出 kitje", "Quit kitje", "kitje afsluiten"), "commands.kitje", glyph::CLOSE, Tint::Accent, &["exit kitje", "kitje quit"]),
];

pub struct Page {
    pub names: Names,
    /// An URI or program to open; "program|arguments" to launch with arguments.
    pub target: &'static str,
    pub glyph: char,
    /// More words that find it, in any language.
    pub keywords: &'static [&'static str],
}

impl Page {
    pub fn action(&self) -> Action {
        match self.target.split_once('|') {
            Some((exe, args)) => Action::Launch { exe: exe.into(), args: args.into() },
            None => Action::Open(self.target.into()),
        }
    }

    /// A page of the Settings app, rather than a classic tool.
    pub fn is_settings_app(&self) -> bool {
        self.target.starts_with("ms-settings:")
    }
}

const fn page(names: Names, target: &'static str, glyph: char, keywords: &'static [&'static str]) -> Page {
    Page { names, target, glyph, keywords }
}

pub const SETTINGS: &[Page] = &[
    page(n("屏幕", "Display", "Beeldscherm"), "ms-settings:display", glyph::DISPLAY, &["显示", "分辨率", "resolution", "缩放", "scale", "亮度", "brightness", "resolutie", "helderheid", "schaal"]),
    page(n("夜间模式", "Night light", "Nachtlampje"), "ms-settings:nightlight", glyph::DISPLAY, &["护眼", "nachtlamp"]),
    page(n("声音", "Sound", "Geluid"), "ms-settings:sound", glyph::VOLUME, &["音量", "volume", "音频", "audio", "麦克风", "microphone", "microfoon"]),
    page(n("通知", "Notifications", "Meldingen"), "ms-settings:notifications", glyph::BELL, &["勿扰", "do not disturb", "niet storen"]),
    page(n("电源和电池", "Power & battery", "Aan/uit en accu"), "ms-settings:powersleep", glyph::BATTERY, &["power", "battery", "电池", "电源", "节能", "aan/uit", "accu", "batterij", "energie"]),
    page(n("存储", "Storage", "Opslag"), "ms-settings:storagesense", glyph::DRIVE, &["磁盘空间", "disk space", "schijfruimte"]),
    page(n("多任务处理", "Multitasking", "Multitasking"), "ms-settings:multitasking", glyph::WINDOW, &["贴靠", "snap", "虚拟桌面", "virtual desktops", "virtuele bureaubladen"]),
    page(n("剪贴板", "Clipboard", "Klembord"), "ms-settings:clipboard", glyph::CLIPBOARD, &["剪贴板历史", "clipboard history"]),
    page(n("系统信息", "About", "Info"), "ms-settings:about", glyph::INFO, &["关于本机", "system info", "电脑名称", "pc name", "版本", "version", "pc-naam", "versie"]),
    page(n("蓝牙和其他设备", "Bluetooth & devices", "Bluetooth en apparaten"), "ms-settings:bluetooth", glyph::BLUETOOTH, &["蓝牙", "设备", "bluetooth", "devices", "apparaten"]),
    page(n("打印机和扫描仪", "Printers & scanners", "Printers en scanners"), "ms-settings:printers", glyph::PRINTER, &["打印", "print", "扫描仪", "afdrukken"]),
    page(n("鼠标", "Mouse", "Muis"), "ms-settings:mousetouchpad", glyph::MOUSE, &["触摸板", "touchpad"]),
    page(n("输入", "Typing", "Typen"), "ms-settings:typing", glyph::KEYBOARD, &["键盘", "keyboard", "toetsenbord"]),
    page(n("WLAN", "Wi-Fi", "Wi-Fi"), "ms-settings:network-wifi", glyph::WIFI, &["wifi", "无线", "wireless", "draadloos"]),
    page(n("网络和 Internet", "Network & internet", "Netwerk en internet"), "ms-settings:network-status", glyph::NETWORK, &["网络", "以太网", "ethernet"]),
    page(n("代理", "Proxy", "Proxy"), "ms-settings:network-proxy", glyph::NETWORK, &["代理服务器", "proxy server", "proxyserver"]),
    page(n("VPN", "VPN", "VPN"), "ms-settings:network-vpn", glyph::SHIELD, &[]),
    page(n("个性化", "Personalization", "Persoonlijke instellingen"), "ms-settings:personalization", glyph::PERSONALIZE, &["外观", "personalisatie"]),
    page(n("背景", "Background", "Achtergrond"), "ms-settings:personalization-background", glyph::PERSONALIZE, &["壁纸", "wallpaper", "桌面背景", "bureaubladachtergrond"]),
    page(n("颜色", "Colors", "Kleuren"), "ms-settings:colors", glyph::PERSONALIZE, &["深色模式", "dark mode", "浅色模式", "light mode", "主题色", "accent", "donkere modus", "lichte modus"]),
    page(n("主题", "Themes", "Thema's"), "ms-settings:themes", glyph::PERSONALIZE, &["theme", "thema"]),
    page(n("任务栏", "Taskbar", "Taakbalk"), "ms-settings:taskbar", glyph::APPS, &[]),
    page(n("字体", "Fonts", "Lettertypen"), "ms-settings:fonts", glyph::FONT, &["font"]),
    page(n("安装的应用", "Installed apps", "Geïnstalleerde apps"), "ms-settings:appsfeatures", glyph::APPS, &["已安装的应用", "apps", "卸载", "uninstall", "应用和功能", "programs", "verwijderen"]),
    page(n("默认应用", "Default apps", "Standaard-apps"), "ms-settings:defaultapps", glyph::APPS, &["默认程序", "打开方式", "standaardapps"]),
    page(n("启动", "Startup", "Opstarten"), "ms-settings:startupapps", glyph::APPS, &["启动应用", "startup apps", "开机启动", "自启动", "opstart-apps"]),
    page(n("你的信息", "Your info", "Uw info"), "ms-settings:yourinfo", glyph::PERSON, &["账户信息", "account", "账户", "账号", "uw gegevens", "je gegevens"]),
    page(n("登录选项", "Sign-in options", "Aanmeldingsopties"), "ms-settings:signinoptions", glyph::LOCK, &["密码", "password", "pin", "windows hello", "wachtwoord"]),
    page(n("日期和时间", "Date & time", "Datum en tijd"), "ms-settings:dateandtime", glyph::CLOCK, &["date", "time", "时间", "日期", "时区", "time zone", "tijdzone"]),
    page(n("语言和区域", "Language & region", "Taal en regio"), "ms-settings:regionlanguage", glyph::LANGUAGE, &["language", "region", "语言", "区域", "输入法", "ime", "taal"]),
    page(n("Windows 更新", "Windows Update", "Windows Update"), "ms-settings:windowsupdate", glyph::UPDATE, &["更新", "update", "系统更新", "bijwerken"]),
    page(n("隐私和安全性", "Privacy & security", "Privacy en beveiliging"), "ms-settings:privacy", glyph::SHIELD, &["隐私", "安全", "security", "权限", "permissions", "machtigingen"]),
    page(n("Windows 安全中心", "Windows Security", "Windows-beveiliging"), "windowsdefender:", glyph::SHIELD, &["defender", "杀毒", "防火墙", "firewall", "antivirus"]),
    page(n("开发者选项", "For developers", "Voor ontwikkelaars"), "ms-settings:developers", glyph::CODE, &["developer mode", "开发人员", "开发者模式", "ontwikkelaarsmodus", "高级", "advanced", "geavanceerd"]),
    page(n("设置", "Settings", "Instellingen"), "ms-settings:", glyph::SETTINGS, &["windows settings", "Windows 设置", "系统设置"]),
    // Classic tools.
    page(n("控制面板", "Control Panel", "Configuratiescherm"), "control.exe", glyph::TOOLS, &["control"]),
    page(n("设备管理器", "Device Manager", "Apparaatbeheer"), "devmgmt.msc", glyph::TOOLS, &["驱动", "driver", "stuurprogramma"]),
    page(n("任务管理器", "Task Manager", "Taakbeheer"), "taskmgr.exe", glyph::TOOLS, &["taskmgr", "进程", "processes", "processen"]),
    page(n("服务", "Services", "Services"), "services.msc", glyph::TOOLS, &[]),
    page(n("磁盘管理", "Disk Management", "Schijfbeheer"), "diskmgmt.msc", glyph::DRIVE, &["分区", "partition", "partitie"]),
    page(n("计算机管理", "Computer Management", "Computerbeheer"), "compmgmt.msc", glyph::TOOLS, &[]),
    page(n("事件查看器", "Event Viewer", "Logboeken"), "eventvwr.msc", glyph::TOOLS, &["日志", "event log"]),
    page(n("任务计划程序", "Task Scheduler", "Taakplanner"), "taskschd.msc", glyph::CLOCK, &["计划任务"]),
    page(n("注册表编辑器", "Registry Editor", "Register-editor"), "regedit.exe", glyph::TOOLS, &["registry", "regedit", "注册表", "register"]),
    page(n("环境变量", "Environment Variables", "Omgevingsvariabelen"), "rundll32.exe|sysdm.cpl,EditEnvironmentVariables", glyph::CODE, &["env", "path", "系统变量"]),
    page(n("系统属性", "System Properties", "Systeemeigenschappen"), "sysdm.cpl", glyph::INFO, &["高级系统设置", "advanced system settings"]),
    page(n("网络连接", "Network Connections", "Netwerkverbindingen"), "ncpa.cpl", glyph::NETWORK, &["网卡", "适配器", "adapter"]),
    page(n("程序和功能", "Programs and Features", "Programma's en onderdelen"), "appwiz.cpl", glyph::APPS, &["卸载程序"]),
    page(n("电源选项", "Power Options", "Energiebeheer"), "powercfg.cpl", glyph::BATTERY, &["电源计划", "power plan", "energiebeheerschema"]),
    page(n("资源监视器", "Resource Monitor", "Broncontrole"), "resmon.exe", glyph::TOOLS, &["resmon"]),
    page(n("本地组策略编辑器", "Local Group Policy Editor", "Editor voor lokaal groepsbeleid"), "gpedit.msc", glyph::TOOLS, &["组策略", "group policy", "gpedit", "groepsbeleid"]),
];
