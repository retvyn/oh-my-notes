use super::*;
use crate::design::{Button, ButtonSize, Card, Item, Notice, Progress, Separator, Spinner, color, geo, icon};
use crate::settings::group;
use gpui::prelude::FluentBuilder;

pub struct Inputs { pub connect: AnyElement, pub token: AnyElement, pub domain: AnyElement, pub connect_open: bool, pub domain_open: bool }

pub fn choosing(s: &CloudStatus) -> bool {
    matches!(s.setup, Some(Setup::Offer { .. })) || s.server.is_none() && matches!(s.setup, Some(Setup::Choose | Setup::Token { .. } | Setup::Address { .. } | Setup::Connecting | Setup::Deploying { .. } | Setup::Failed { .. }))
}

pub fn not_a_link() -> &'static str {
    tr("没认出这是服务器的连接链接。连接链接长这样：https://ohmynotes-sync.你的名字.workers.dev/pair#qk_…，在已经连上的设备上点「设置 › 同步 › 添加设备」就能拿到一条。", "That doesn’t look like a server’s connection link, which looks like https://ohmynotes-sync.yourname.workers.dev/pair#qk_…. Get one with Settings › Sync › Add Device on a device that’s connected.")
}

fn what_link_is() -> &'static str {
    tr("粘贴服务器的连接链接，它长这样：https://….workers.dev/pair#qk_…。部署完成时 Oh My Notes 显示过它；在已经连上的设备上点「设置 › 同步 › 添加设备」也能拿到一条新的。只有服务器地址也可以，粘贴进来会告诉你下一步。", "Paste the server’s connection link, which looks like https://….workers.dev/pair#qk_…. Oh My Notes showed it when the server was deployed; Settings › Sync › Add Device on a device that’s connected gives a new one. The server’s address alone works too: paste it and you’re told what’s next.")
}

pub fn address_card(base: &str, cloudflare: bool, on: &OnAct, connect: Option<AnyElement>, busy: bool, cancel: bool) -> Card {
    let g = geo();
    let head = |t: &'static str| div().text_size(px(g.text)).line_height(px(g.text * 1.375)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(t);
    let section = || div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(8.));
    Card::new("sync-own-address").w_full()
        .child(section().pt(px(16.))
            .child(div().text_size(px(g.text + 3.)).line_height(px(g.text + 9.)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground()).child(crate::localized_format!("还差 {} 的钥匙", "{}’s key is missing", host(base))))
            .child(muted(tr("这是服务器的地址。连接还要服务器的钥匙，钥匙在一条链接里，长这样：https://…/pair#qk_…（「#」后面就是钥匙）。两种拿法：", "That’s the server’s address. Connecting also takes the server’s key, which comes in a link like https://…/pair#qk_… (the key is what follows the #). Two ways to get one:"))))
        .child(Separator::new())
        .child(section()
            .child(head(tr("有已经连上的设备", "A device that’s connected")))
            .child(muted(tr("在那台设备上打开「设置 › 同步」，点「添加设备」，把它显示的链接粘贴到这里。", "On it, open Settings › Sync and choose Add Device, then paste the link it shows here.")))
            .when_some(connect, |d, c| d.child(div().w_full().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(c))
                .child(Button::primary("sync-own-connect").sized(ButtonSize::Sm).label(tr("连接", "Connect")).disabled(busy).on_click(send(on, Act::Connect))))))
        .child(Separator::new())
        .child(section()
            .child(head(tr("没有已经连上的设备", "No device connected")))
            .child(muted(tr("用这台服务器所在的 Cloudflare 账号生成一把新钥匙，这台电脑随即连上，并显示新的连接链接。旧的钥匙和链接会失效，已经连上的设备不受影响。", "Make a new key with the Cloudflare account the server runs on; this computer connects with it and shows the new connection link. The old key and links stop working; devices already connected stay connected.")))
            .child(div().flex().items_center().gap(px(8.))
                .child(Button::outline("sync-own-recover").sized(ButtonSize::Sm).label(if cloudflare { tr("用保存的 Cloudflare 授权找回", "Find with the Saved Cloudflare Access") } else { tr("用 Cloudflare 找回…", "Find with Cloudflare…") }).disabled(busy).on_click(send(on, Act::Recover(base.to_string()))))
                .when(cancel, |d| d.child(Button::ghost("sync-own-address-cancel").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(send(on, Act::DismissSetup))))))
}

fn known_group(s: &CloudStatus, on: &OnAct) -> Option<AnyElement> {
    if s.known.is_empty() { return None }
    let rows = s.known.iter().take(3).enumerate().map(|(i, b)| div().w_full().child(Item::new(host(b))
        .description(Some(tr("这台设备以前连接过它。", "This device was connected to it before.").to_string()))
        .child(Button::outline(("sync-own-reconnect", i)).sized(ButtonSize::Sm).label(tr("重新连接", "Reconnect")).on_click(send(on, Act::Reconnect(b.clone()))))).into_any_element()).collect();
    Some(group("sync-own-known", Some(tr("之前连接过的服务器", "Servers connected before")), rows).into_any_element())
}

pub fn offer(link: &str, on: &OnAct) -> Option<Notice> {
    let c = fdl_core::remote::cloud::local::Connection::parse(link)?;
    Some(Notice::new(tr("只连接你自己部署的、或者信任的人给你的服务器。连接后可以选择哪些文件夹和它同步。", "Only connect to a server you deployed yourself or got from someone you trust. Once connected, you choose which folders sync with it."))
        .title(crate::localized_format!("连接到 {}？", "Connect to {}?", host(&c.base)))
        .action(Button::primary("sync-own-offer-connect").sized(ButtonSize::Sm).label(tr("连接", "Connect")).on_click(send(on, Act::ConnectTo(link.to_string()))))
        .action(Button::outline("sync-own-offer-cancel").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(send(on, Act::DismissSetup))))
}

fn text_sm(s: impl Into<SharedString>) -> Div { div().text_size(px(geo().text)).line_height(px(geo().text * 1.5)).child(crate::ui::ui_para(s.into())) }
fn muted(s: impl Into<SharedString>) -> Div { text_sm(s).text_color(color::muted_foreground()) }

pub fn step_text(i: usize) -> &'static str {
    match i {
        0 => tr("正在检查 Cloudflare 账号…", "Checking your Cloudflare account…"),
        1 => tr("正在创建数据库…", "Making the database…"),
        2 => tr("正在准备存储…", "Setting up storage…"),
        3 => tr("正在上传服务器…", "Uploading the server…"),
        4 => tr("正在分配地址…", "Giving it an address…"),
        _ => tr("正在等它启动…", "Waiting for it to start…"),
    }
}

pub fn setup(s: &CloudStatus, on: &OnAct, inputs: Option<Inputs>) -> Div {
    let g = geo();
    let busy = matches!(s.setup, Some(Setup::Connecting | Setup::Deploying { .. }));
    let (connect, token, domain, connect_open, domain_open) = inputs.map_or((None, None, None, false, false), |i| (Some(i.connect), Some(i.token), Some(i.domain), i.connect_open, i.domain_open));
    let failure = match &s.setup { Some(Setup::Failed { message }) => Some(Notice::new(message.clone()).title(tr("没能完成", "That didn’t work")).action(Button::outline("sync-own-dismiss").sized(ButtonSize::Sm).label(tr("知道了", "OK")).on_click(send(on, Act::DismissSetup)))), _ => None };
    let offered = match &s.setup { Some(Setup::Offer { link }) => offer(link, on), _ => None };
    if let Some(Setup::Address { base, cloudflare }) = &s.setup { return div().w_full().flex().flex_col().gap(px(g.section_gap)).children(offered).children(failure).child(address_card(base, *cloudflare, on, connect, busy, true)) }
    let connect_row = div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
        .child(muted(what_link_is()))
        .child(div().w_full().flex().items_center().gap(px(8.))
            .children(connect.map(|c| div().flex_1().min_w_0().child(c)))
            .child(Button::primary("sync-own-connect").sized(ButtonSize::Sm).label(tr("连接", "Connect")).disabled(busy)
                .when(matches!(s.setup, Some(Setup::Connecting)), |b| b.label(tr("正在连接…", "Connecting…")))
                .on_click(send(on, Act::Connect))));
    let connect_group = group("sync-own-connect-group", Some(tr("连接已有的服务器", "Connect to a server you have")), vec![connect_row.into_any_element()]);
    let title = |t: &'static str| div().text_size(px(g.text + 3.)).line_height(px(g.text + 9.)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground()).child(t);
    let body = div().w_full().flex().flex_col().gap(px(g.section_gap)).children(offered).children(failure);
    let body = body.children(known_group(s, on));
    match s.setup {
        Some(Setup::Deploying { step, of }) => body.child(Card::new("sync-own-deploying").w_full().px(px(g.item_px)).py(px(20.)).gap(px(12.))
            .child(title(tr("正在部署到 Cloudflare", "Deploying to Cloudflare")))
            .child(div().flex().items_center().gap(px(8.)).child(Spinner::new(14.).id("sync-own-deploy-spin")).child(text_sm(step_text(step)).text_color(color::foreground())))
            .child(Progress::new((step as f32 + 0.5) / of.max(1) as f32).id("sync-own-deploy-progress"))
            .child(muted(tr("大约一分钟，完成后这台电脑就连上了。", "About a minute; this computer is connected when it’s done.")).text_size(px(g.text_xs)))),
        Some(Setup::Token { china, ref recover }) => {
            let finding = recover.is_some();
            let wants_domain = !finding && (china || domain_open);
            let card = Card::new("sync-own-token").w_full().px(px(g.item_px)).py(px(20.)).gap(px(12.))
                .child(div().flex().items_center().gap(px(8.)).child(Spinner::new(14.).id("sync-own-token-spin")).child(title(tr("等你复制令牌…", "Waiting for you to copy the token…"))))
                .child(muted(if finding { tr("在打开的 Cloudflare 页面里，确认登录的是这台服务器所在的账号，点「继续」，再点「创建令牌」，然后点「复制」。回到 Oh My Notes 就会自动找回。", "On the Cloudflare page that opened, make sure you’re signed in to the account the server runs on, then choose Continue, Create Token and Copy. Finding it starts on its own when you come back to Oh My Notes.") } else { tr("在打开的 Cloudflare 页面里点「继续」，再点「创建令牌」，然后点「复制」。回到 Oh My Notes 就会自动开始部署。还没有 Cloudflare 账号的话，先免费注册一个。", "On the Cloudflare page that opened, choose Continue, then Create Token, then Copy. Deploying starts on its own when you come back to Oh My Notes. No Cloudflare account yet? Sign up for free first.") }))
                .when(wants_domain, |c| c
                    .child(muted(if china { tr("看起来你在中国大陆：workers.dev 地址在大陆访问不了。先填一个你在 Cloudflare 上的域名下的地址（比如 sync.example.com），再去复制令牌。", "It looks like you’re in mainland China, where workers.dev addresses can’t be reached. First enter an address on a domain you have in Cloudflare (like sync.example.com), then copy the token.") } else { tr("服务器会用这个地址，它的域名要在你的 Cloudflare 账号里。", "The server takes this address; its domain must be in your Cloudflare account.") }))
                    .children(domain))
                .when(!wants_domain && !finding, |c| c.child(div().child(Button::link("sync-own-show-domain").sized(ButtonSize::Sm).label(tr("使用自己的域名…", "Use a domain of your own…")).on_click(send(on, Act::ShowDomain)))))
                .child(Separator::new())
                .child(muted(tr("没有自动开始？把令牌粘贴到这里：", "Didn’t start on its own? Paste the token here:")).text_size(px(g.text_xs)))
                .child(div().w_full().flex().items_center().gap(px(8.))
                    .children(token.map(|t| div().flex_1().min_w_0().child(t)))
                    .child(Button::primary("sync-own-deploy").sized(ButtonSize::Sm).label(if finding { tr("找回", "Find") } else { tr("部署", "Deploy") }).on_click(send(on, Act::Deploy))))
                .child(div().flex().items_center().gap(px(8.))
                    .child(Button::outline("sync-own-token-page").sized(ButtonSize::Sm).icon("globe").label(tr("重新打开 Cloudflare", "Open Cloudflare Again")).on_click(send(on, Act::OpenTokenPage)))
                    .child(Button::outline("sync-own-token-cancel").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(send(on, Act::DismissSetup))));
            body.child(card)
        }
        _ => {
            let start = Card::new("sync-own-intro").w_full().items_center().px(px(32.)).py(px(28.)).gap(px(10.))
                .child(div().size(px(48.)).rounded_full().bg(color::muted()).flex().items_center().justify_center().child(icon("cloud", 22., color::foreground())))
                .child(div().pt(px(4.)).child(title(tr("用你自己的服务器同步", "Sync through a server of your own"))))
                .child(muted(tr("将同步服务一键部署到你自己的 Cloudflare 账号，大约一分钟。Oh My Notes 不提供官方托管存储，所有数据都保存在你自己的服务端。", "Deploy the sync server to your own Cloudflare account in about a minute. Oh My Notes does not offer hosted storage; all data stays on your own server.")).max_w(px(440.)).text_center())
                .child(div().pt(px(6.)).child(Button::primary("sync-own-start").label(tr("部署到 Cloudflare", "Deploy to Cloudflare")).disabled(busy).on_click(send(on, Act::StartDeploy))))
                .when(!connect_open && !matches!(s.setup, Some(Setup::Connecting)), |c| c.child(Button::link("sync-own-show-connect").sized(ButtonSize::Sm).label(tr("已经有服务器？连接它", "Have a server? Connect to it")).on_click(send(on, Act::ShowConnect))));
            body.child(start).when(connect_open || matches!(s.setup, Some(Setup::Connecting)), |b| b.child(connect_group))
        }
    }
}

pub fn host(base: &str) -> String { fdl_core::remote::cloud::local::host(base).replace('_', ":") }

pub fn server_card(s: &CloudStatus, srv: &OwnServer, on: &OnAct) -> Card {
    let g = geo();
    let info = srv.info.as_ref();
    let storage = info.map(|i| if i.storage == "r2" { "R2" } else { "Durable Objects" });
    let region = info.map(|i| region_name(&i.region));
    let desc = [info.map(|i| crate::localized_format!("版本 {}", "Version {}", i.version)), storage.map(String::from), region].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let app = env!("CARGO_PKG_VERSION");
    let older = info.is_some_and(|i| fdl_core::remote::cloud::deploy::older(&i.version, app));
    let mut card = Card::new("sync-own-server").w_full()
        .child(div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().items_center().gap(px(12.))
            .child(div().size(px(40.)).flex_none().rounded_full().bg(color::muted()).flex().items_center().justify_center().child(icon("cloud", 18., color::foreground())))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                .child(div().text_size(px(g.text)).line_height(px(g.text * 1.375)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).truncate().child(host(&srv.base)))
                .child(div().text_size(px(g.text)).line_height(px(g.text * 1.5)).text_color(color::muted_foreground()).truncate().child(if desc.is_empty() { tr("你自己的服务器", "Your own server").to_string() } else { desc }))));
    if info.is_some_and(|i| i.key != "set") {
        card = card.child(Separator::new()).child(div().px(px(g.item_px)).py(px(g.item_py)).child(Notice::new(tr("服务器还没有设置密钥（OH_MY_NOTES_KEY），新设备连不上。在这里点「更换密钥」生成一个。", "The server has no key set (OH_MY_NOTES_KEY), so new devices can’t connect. Choose Change Key here to make one.")).plain()));
    }
    if let Some(u) = &s.usage {
        let q = u.quota.max(1) as f32;
        card = card.child(Separator::new()).child(div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
            .child(div().flex().items_center().justify_between().gap(px(12.))
                .child(div().text_size(px(g.text)).line_height(px(g.text * 1.375)).text_color(color::foreground()).child(tr("空间", "Storage")))
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().text_size(px(g.text)).line_height(px(g.text * 1.5)).text_color(color::muted_foreground()).child(crate::localized_format!("已用 {} / {}", "{} of {} used", size(u.current + u.history), size(u.quota))))
                    .child(Button::ghost("sync-own-manage").sized(ButtonSize::Sm).label(tr("管理", "Manage")).icon_end("chevron-right").on_click(send(on, Act::Go(Some(super::page::Sub::Space)))))))
            .child(Progress::new(u.current as f32 / q).then(u.history as f32 / q))
            .child(div().text_size(px(g.text_xs)).line_height(px(crate::design::text::xs_line())).text_color(color::muted_foreground()).child(tr("用量和配额由你自己的 Cloudflare 账号与套餐决定，超出额度时 Cloudflare 会按你的账号规则计费或限制访问。", "Usage and quotas are governed by your own Cloudflare account and plan; Cloudflare bills or limits your account if you exceed its allowance."))));
    }
    card = card.child(Separator::new()).child(div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_wrap().gap(px(8.))
        .when(crate::cloud::selfhost_entries(), |d| d.child(Button::primary("sync-own-pair").sized(ButtonSize::Sm).icon("plus").label(tr("添加设备", "Add Device")).on_click(send(on, Act::PairDevice))))
        .child(Button::outline("sync-own-rotate").sized(ButtonSize::Sm).label(tr("更换密钥…", "Change Key…")).on_click(send(on, Act::RotateKey)))
        .when(older, |d| d.child(Button::outline("sync-own-upgrade").sized(ButtonSize::Sm).label(crate::localized_format!("升级到 {}", "Upgrade to {}", app)).on_click(send(on, Act::UpgradeServer)))));
    if let Some(Setup::Link { link, expires, key, .. }) = &s.setup { card = card.child(Separator::new()).child(link_row(link, *expires, *key, on)) }
    card
}

pub fn keep_notice(link: &str, on: &OnAct) -> Card {
    let g = geo();
    let (copy, save, done) = (link.to_string(), link.to_string(), on.clone());
    Card::new("sync-own-keep").w_full().child(div().w_full().px(px(g.item_px)).py(px(16.)).flex().gap(px(16.))
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.))
            .child(div().text_size(px(g.text + 3.)).line_height(px(g.text + 9.)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground()).child(tr("存好这条连接链接", "Keep this connection link")))
            .child(muted(tr("它是服务器的钥匙：别的电脑和网页版连接这台服务器都要用它。存到密码管理器，或者存成文件放在安全的地方，别发给别人。以后也可以在已经连上的设备上点「添加设备」，拿一条一次性的新链接。", "It’s the server’s key: other computers and the web app connect to this server with it. Keep it in a password manager, or save it to a file somewhere safe, and don’t share it. A device that’s connected can always make a one-time link with Add Device.")))
            .child(div().w_full().px(px(8.)).py(px(6.)).rounded(px(6.)).bg(color::muted()).text_size(px(g.text_xs)).line_height(px(crate::design::text::xs_line())).text_color(color::foreground()).font_family(crate::theme::MONO_FONT).child(link.to_string()))
            .child(div().flex().flex_wrap().gap(px(8.))
                .child(Button::primary("sync-own-keep-copy").sized(ButtonSize::Sm).icon("copy").label(tr("复制链接", "Copy Link")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))))
                .child(Button::outline("sync-own-keep-save").sized(ButtonSize::Sm).label(tr("存成文件…", "Save to a File…")).on_click(send(on, Act::SaveLink(save.clone()))))
                .child(Button::ghost("sync-own-keep-done").sized(ButtonSize::Sm).label(tr("已经存好了", "I’ve Kept It")).on_click(move |_, w, cx| done(Act::DismissSetup, w, cx))))))
}

pub fn link_file(link: &str, base: &str) -> String {
    crate::localized_format!("Oh My Notes 同步服务器的连接链接\n\n服务器：{}\n连接链接（服务器的钥匙，别发给别人）：\n{}\n\n在另一台设备上连接：打开 Oh My Notes 的「设置 › 同步 › 自己的服务器」，把上面的链接粘贴进去，点「连接」。\n", "Oh My Notes sync server connection link\n\nServer: {}\nConnection link (the server’s key; don’t share it):\n{}\n\nTo connect another device: in Oh My Notes, open Settings › Sync › Your own server, paste the link above and choose Connect.\n", host(base), link)
}

fn link_row(link: &str, expires: Option<u64>, key: bool, on: &OnAct) -> AnyElement {
    let g = geo();
    let title = if key { tr("新的密钥", "The new key") } else { tr("添加设备", "Add a device") };
    let text = if key { tr("旧的连接链接已经失效，已连接的设备不受影响。这个链接只显示这一次，需要时保存到密码管理器。", "The old connection link no longer works; devices already connected stay connected. This link is shown only now: keep it in a password manager if you need it.").to_string() } else {
        let until = expires.map(|e| crate::ui::format_time(e / 1000)).unwrap_or_default();
        crate::localized_format!("在另一台电脑上把链接粘贴到「设置 › 同步 › 自己的服务器」。只能用一次，{}前有效。", "On another computer, paste the link in Settings › Sync › Your own server. It works once, until {}.", until)
    };
    let (copy, done) = (link.to_string(), on.clone());
    div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().gap(px(16.))
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.))
            .child(div().text_size(px(g.text)).line_height(px(g.text * 1.375)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(title))
            .child(muted(text))
            .child(div().w_full().px(px(8.)).py(px(6.)).rounded(px(6.)).bg(color::muted()).text_size(px(g.text_xs)).line_height(px(crate::design::text::xs_line())).text_color(color::foreground()).font_family(crate::theme::MONO_FONT).child(link.to_string()))
            .child(div().flex().gap(px(8.))
                .child(Button::outline("sync-own-copy").sized(ButtonSize::Sm).icon("copy").label(tr("拷贝链接", "Copy Link")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))))
                .child(Button::ghost("sync-own-link-done").sized(ButtonSize::Sm).label(tr("完成", "Done")).on_click(move |_, w, cx| done(Act::DismissSetup, w, cx)))))
        .into_any_element()
}

pub fn region_name(r: &str) -> String {
    match r {
        "enam" => tr("北美东部", "Eastern North America"), "wnam" => tr("北美西部", "Western North America"), "sam" => tr("南美", "South America"),
        "weur" => tr("西欧", "Western Europe"), "eeur" => tr("东欧", "Eastern Europe"), "apac" => tr("亚太", "Asia-Pacific"), "oc" => tr("大洋洲", "Oceania"),
        "afr" => tr("非洲", "Africa"), "me" => tr("中东", "Middle East"), _ => tr("自动", "Automatic"),
    }.to_string()
}

pub fn disconnected(srv: &OwnServer, s: &CloudStatus, on: &OnAct, inputs: Option<Inputs>) -> Div {
    let g = geo();
    let c = Card::new("sync-own-gone").w_full().child(div().w_full().px(px(g.item_px)).py(px(g.item_py)).child(
        Notice::new(crate::localized_format!("这台设备和 {} 的连接断开了（可能在别的设备上被移除，或者服务器换了钥匙）。文件夹都还在，重新连上就接着同步。", "This device is no longer connected to {} (it may have been removed on another device, or the server’s key was changed). Your folders are all still here and sync again once it’s connected.", host(&srv.base))).plain()));
    let page = div().w_full().flex().flex_col().gap(px(geo().section_gap)).child(c);
    if matches!(s.setup, None | Some(Setup::Choose)) || matches!(&s.setup, Some(Setup::Address { base, .. }) if *base == srv.base) {
        let connect = inputs.map(|i| i.connect);
        return page.child(address_card(&srv.base, srv.cloudflare, on, connect, false, false));
    }
    page.child(setup(&CloudStatus { setup: s.setup.clone(), known: s.known.clone(), ..Default::default() }, on, inputs))
}

pub fn footer(on: &OnAct) -> Div {
    let row = Item::new(tr("断开连接", "Disconnect").to_string())
        .description(Some(tr("这台电脑不再和这台服务器同步，文件都会保留。服务器和其他设备不受影响；要删除服务器，在 Cloudflare 里删掉这个 Worker。", "This computer stops syncing with the server; its files stay. The server and other devices are unaffected; to remove the server, delete its Worker in Cloudflare.").to_string()))
        .child(Button::outline("sync-own-disconnect").sized(ButtonSize::Sm).label(tr("断开连接", "Disconnect")).on_click(send(on, Act::SignOut)));
    group("sync-own-footer", None, vec![div().w_full().child(row).into_any_element()])
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input { Connect, Token, Domain }

struct Boxes { connect: Entity<crate::input::TextField>, token: Entity<crate::input::TextField>, domain: Entity<crate::input::TextField>, _subs: Vec<Subscription> }
impl Global for Boxes {}

impl Boxes {
    fn of(&self, i: Input) -> &Entity<crate::input::TextField> { match i { Input::Connect => &self.connect, Input::Token => &self.token, Input::Domain => &self.domain } }
}

pub fn text(i: Input, cx: &App) -> String { cx.try_global::<Boxes>().map(|b| b.of(i).read(cx).text.clone()).unwrap_or_default() }

pub fn clear(i: Input, cx: &mut App) { if let Some(e) = cx.try_global::<Boxes>().map(|b| b.of(i).clone()) { e.update(cx, |f, cx| f.set_text("", cx)) } }

pub fn inputs(cx: &mut Context<Workspace>) -> Inputs {
    if !cx.has_global::<Boxes>() {
        let field = |placeholder: &'static str, mono: bool, cx: &mut Context<Workspace>| cx.new(|cx| { let mut f = crate::input::TextField::new(placeholder, cx); f.mono = mono; f });
        let connect = field("https://…/pair#…", true, cx);
        let token = field("Cloudflare API 令牌", true, cx);
        let domain = field("sync.example.com", false, cx);
        let submit = |act: Act| move |_: Entity<crate::input::TextField>, ev: &crate::input::TextFieldEvent, cx: &mut App| {
            if *ev != crate::input::TextFieldEvent::Submit { return }
            match act {
                Act::Connect => { let t = text(Input::Connect, cx); if !t.trim().is_empty() { Cloud::connect(&t, cx) } }
                _ => {
                    let (t, d) = (text(Input::Token, cx), text(Input::Domain, cx));
                    if t.trim().is_empty() { return }
                    match Cloud::status(cx).setup.clone() { Some(Setup::Token { recover: Some(base), .. }) => Cloud::recover(Some(&t), &base, cx), _ => Cloud::deploy(&t, Some(d.trim().to_string()).filter(|d| !d.is_empty()), cx) }
                    clear(Input::Token, cx)
                }
            }
        };
        let subs = vec![App::subscribe(cx, &connect, submit(Act::Connect)), App::subscribe(cx, &token, submit(Act::Deploy)), App::subscribe(cx, &domain, submit(Act::Deploy))];
        cx.set_global(Boxes { connect, token, domain, _subs: subs });
    }
    let b = cx.global::<Boxes>();
    let boxed = |id: &'static str, e: &Entity<crate::input::TextField>| crate::design::Field::new(id).w_full().child(div().flex_1().min_w_0().flex().child(e.clone())).into_any_element();
    let f = cx.try_global::<Flow>().cloned().unwrap_or_default();
    Inputs { connect: boxed("sync-own-connect-field", &b.connect), token: boxed("sync-own-token-field", &b.token), domain: boxed("sync-own-domain-field", &b.domain), connect_open: f.connect_open, domain_open: f.domain_open }
}

#[derive(Clone, Default)]
pub struct Flow { pub connect_open: bool, pub domain_open: bool, tried: String }
impl Global for Flow {}

pub fn open(i: Input, cx: &mut App) {
    let mut f = cx.try_global::<Flow>().cloned().unwrap_or_default();
    match i { Input::Connect => f.connect_open = true, Input::Domain => f.domain_open = true, Input::Token => {} }
    cx.set_global(f)
}

pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut front = true;
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let go = cx.update(|cx| {
                let Some(Setup::Token { china, recover }) = Cloud::status(cx).setup.clone() else { return false };
                let now = cx.active_window().is_some();
                let back = now && !front;
                front = now;
                if !back { return true }
                let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) else { return true };
                let clip = clip.trim().to_string();
                let mut f = cx.try_global::<Flow>().cloned().unwrap_or_default();
                if !fdl_core::remote::cloud::deploy::looks_like_token(&clip) || f.tried == clip { return true }
                f.tried = clip.clone();
                if let Some(base) = recover { cx.set_global(f); Cloud::recover(Some(&clip), &base, cx); clear(Input::Token, cx); return false }
                let wants_domain = china || f.domain_open;
                cx.set_global(f);
                let domain = text(Input::Domain, cx).trim().to_string();
                if wants_domain && domain.is_empty() {
                    if let Some(e) = cx.try_global::<Boxes>().map(|b| b.token.clone()) { e.update(cx, |t, cx| t.set_text(&clip, cx)) }
                    return true
                }
                Cloud::deploy(&clip, Some(domain).filter(|d| !d.is_empty()), cx);
                clear(Input::Token, cx);
                false
            });
            if !go { break }
        }
    }).detach()
}
