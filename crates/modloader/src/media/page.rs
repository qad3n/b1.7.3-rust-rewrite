use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::time::Duration;

// streaming services serve their full page with a track title only to browsers
const AGENT: &str = "Mozilla/5.0";
const SCHEMES: [&str; 2] = ["https://", "http://"];
const LOCAL_HOST: &str = "localhost";
const YOUTUBE_HOSTS: [&str; 2] = ["youtube.com", "youtu.be"];
// a page title ends with its site name after one of these
const SITE_SEPARATORS: [&str; 3] = [" | ", " - ", " \u{2013} "];
// apple music starts its titles with a left to right mark and spaces its own name with a no break space
const INVISIBLE: char = '\u{200e}';
const NO_BREAK_SPACE: char = '\u{a0}';
// a page fetch follows this many redirects and gives up after the time
const REDIRECTS: u32 = 5;
const FETCH_TIME: Duration = Duration::from_secs(20);

// ranges no public host lives in that std has no stable test for, this network carrier nat protocol assignments
// benchmarking and reserved with broadcast
const HIDDEN_V4: [(Ipv4Addr, u32); 5] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];
// ipv4 compatible unique local link local old site local documentation discard local nat64 and 6to4
const HIDDEN_V6: [(Ipv6Addr, u32); 8] = [
    (Ipv6Addr::UNSPECIFIED, 96),
    (Ipv6Addr::new(0xFC00, 0, 0, 0, 0, 0, 0, 0), 7),
    (Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xFEC0, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0x2001, 0xDB8, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64),
    (Ipv6Addr::new(0x64, 0xFF9B, 1, 0, 0, 0, 0, 0), 48),
    (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
];
// the well known nat64 prefix carries an ipv4 address in its last 32 bits
const NAT64: (Ipv6Addr, u32) = (Ipv6Addr::new(0x64, 0xFF9B, 0, 0, 0, 0, 0, 0), 96);
const ENTITIES: [(&str, &str); 6] =
    [("&amp;", "&"), ("&quot;", "\""), ("&#39;", "'"), ("&#x27;", "'"), ("&lt;", "<"), ("&gt;", ">")];

pub fn isLink(text: &str) -> bool { SCHEMES.iter().any(|scheme| hasScheme(text, scheme)) }

pub fn youtube(link: &str) -> bool
{
    host(link).is_some_and(|host| {
        YOUTUBE_HOSTS.iter().any(|youtube| host == *youtube || host.ends_with(&format!(".{youtube}")))
    })
}

fn host(link: &str) -> Option<String>
{
    let rest: &str = SCHEMES.iter().find_map(|scheme| link.get(scheme.len()..).filter(|_| hasScheme(link, scheme)))?;
    let authority: &str = rest.split(['/', '?', '#']).next()?;
    let host: &str = authority.rsplit('@').next()?;
    let name: &str = match host.strip_prefix('[')
    {
        Some(bracketed) => bracketed.split(']').next()?,
        None => host.split(':').next()?,
    };
    Some(name.to_ascii_lowercase())
}

fn hasScheme(link: &str, scheme: &str) -> bool
{
    link.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
}

// a web page on a public host, never a file or a machine on the server's own network
pub fn check(link: &str) -> Result<(), String> { checkWith(link, &resolve) }

// as check with the name lookup given, every address a name has must be public
pub fn checkWith(link: &str, resolve: &dyn Fn(&str) -> io::Result<Vec<IpAddr>>) -> Result<(), String>
{
    let name: String = host(link).ok_or("the link must start with https://")?;
    let local: bool = name.is_empty() || name == LOCAL_HOST || name.parse::<IpAddr>().is_ok();
    if local
    {
        return Err("the link must name a website".to_owned());
    }

    let addresses: Vec<IpAddr> = resolve(&name).map_err(|error| format!("could not find {name}: {error}"))?;
    if addresses.is_empty() || !addresses.iter().copied().all(public)
    {
        return Err("the link must name a public website".to_owned());
    }

    Ok(())
}

fn resolve(name: &str) -> io::Result<Vec<IpAddr>>
{
    Ok((name, 0).to_socket_addrs()?.map(|address| address.ip()).collect())
}

pub fn public(address: IpAddr) -> bool
{
    match address
    {
        IpAddr::V4(address) => publicV4(address),
        IpAddr::V6(address) => publicV6(address),
    }
}

fn publicV4(address: Ipv4Addr) -> bool
{
    let special: bool = address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
        || address.is_documentation()
        || address.is_multicast();
    let bits: u32 = address.to_bits();
    !special && !HIDDEN_V4.iter().any(|(network, prefix)| within(bits.into(), network.to_bits().into(), *prefix + 96))
}

fn publicV6(address: Ipv6Addr) -> bool
{
    if address.is_loopback() || address.is_unspecified() || address.is_multicast()
    {
        return false;
    }

    let bits: u128 = address.to_bits();
    let (nat64, prefix): (Ipv6Addr, u32) = NAT64;
    if let Some(mapped) = address.to_ipv4_mapped()
    {
        return publicV4(mapped);
    }

    if within(bits, nat64.to_bits(), prefix)
    {
        return publicV4(Ipv4Addr::from_bits(bits as u32));
    }

    !HIDDEN_V6.iter().any(|(network, prefix)| within(bits, network.to_bits(), *prefix))
}

// both addresses as 128 bits, ipv4 ones shifted into the low end with their prefix grown to match
fn within(address: u128, network: u128, prefix: u32) -> bool
{
    let mask: u128 = u128::MAX.checked_shl(128 - prefix).unwrap_or(0);
    address & mask == network & mask
}

// where a redirect points, refused like a first link once it leaves the public web
pub fn hop(from: &str, location: &str, resolve: &dyn Fn(&str) -> io::Result<Vec<IpAddr>>) -> Result<String, String>
{
    let next: String = joined(from, location).ok_or("the link moved somewhere unknown")?;
    checkWith(&next, resolve)?;
    Ok(next)
}

fn joined(from: &str, location: &str) -> Option<String>
{
    if isLink(location)
    {
        return Some(location.to_owned());
    }

    let scheme: &str = SCHEMES.iter().find(|scheme| hasScheme(from, scheme))?;
    if let Some(rest) = location.strip_prefix("//")
    {
        return Some(format!("{scheme}{rest}"));
    }

    let rest: &str = &from[scheme.len()..];
    let origin: &str = &from[..scheme.len() + rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if location.starts_with('/')
    {
        return Some(format!("{origin}{location}"));
    }

    let path: &str = from[origin.len()..].split(['?', '#']).next().unwrap_or_default();
    let folder: &str = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    Some(format!("{origin}{folder}/{location}"))
}

// redirects are followed here so each hop is checked as the first link was
fn fetch(link: &str) -> Result<String, String>
{
    let config: ureq::config::Config = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(FETCH_TIME))
        .build();
    let agent: ureq::Agent = ureq::Agent::new_with_config(config);

    let mut link: String = link.to_owned();
    for _ in 0..=REDIRECTS
    {
        let mut response: ureq::http::Response<ureq::Body> = agent
            .get(&link)
            .header("User-Agent", AGENT)
            .call()
            .map_err(|error| format!("could not open the link: {error}"))?;
        if !response.status().is_redirection()
        {
            return response.body_mut().read_to_string().map_err(|error| format!("could not read the link: {error}"));
        }

        let location: &str = response
            .headers()
            .get(ureq::http::header::LOCATION)
            .and_then(|location| location.to_str().ok())
            .ok_or("the link moved somewhere unknown")?;
        link = hop(&link, location, &resolve)?;
    }

    Err("the link moved too many times".to_owned())
}

// the song a page names, from its title without the site name
pub fn title(link: &str) -> Result<String, String>
{
    let html: String = fetch(link)?;

    let mut title: String = decoded(element(&html, "title").ok_or("the link names no song")?);
    let site: Option<String> = meta(&html, "og:site_name").map(decoded);

    // the site may name itself longer in its meta than in its title as apple music adds web player
    if let Some(site) = site
    {
        for separator in SITE_SEPARATORS
        {
            if let Some((kept, tail)) = title.rsplit_once(separator)
                && !tail.is_empty()
                && site.starts_with(tail)
            {
                title = kept.to_owned();
            }
        }
    }

    if title.trim().is_empty()
    {
        return Err("the link names no song".to_owned());
    }

    Ok(title.trim().to_owned())
}

fn element<'a>(html: &'a str, name: &str) -> Option<&'a str>
{
    let open: usize = html.find(&format!("<{name}"))?;
    let start: usize = open + html[open..].find('>')? + 1;
    let end: usize = start + html[start..].find(&format!("</{name}>"))?;
    Some(&html[start..end])
}

fn meta<'a>(html: &'a str, property: &str) -> Option<&'a str>
{
    let marker: String = format!("property=\"{property}\" content=\"");
    let start: usize = html.find(&marker)? + marker.len();
    let end: usize = start + html[start..].find('"')?;
    Some(&html[start..end])
}

fn decoded(text: &str) -> String
{
    let mut text: String = text.replace(INVISIBLE, "").replace(NO_BREAK_SPACE, " ");
    for (entity, plain) in ENTITIES
    {
        text = text.replace(entity, plain);
    }
    text.trim().to_owned()
}
