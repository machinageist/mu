// Author: machinageist
// Date: 2026-11-09
// Description: mu CLI, reads markup or data from a file, stdin or a URL and prints it formatted for the terminal
// Notes: Renders into one buffer, then either pages it or writes it in a single call;
// a closed pipe (`| head`) is not an error

mod fetch;
mod pager;
mod term;

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::process::ExitCode;

use mu::{
    CellSize, Format, ImageMode, ImageOptions, InteractiveRendered, Options, Protocol, Rendered,
    extract, outline, present_interactive, present_interactive_web, present_outlined, sniff,
    sniff_bytes,
};

const USAGE: &str = "\
Usage: mu [OPTIONS] [FILE | URL]

Present Markdown, HTML, reStructuredText, Org, AsciiDoc, man pages, Jupyter notebooks,
EPUB books, PDF (with poppler's pdftotext), JSON, YAML, TOML, CSV, TSV, XML or source code
in the terminal. Reads FILE, or stdin when FILE is - or absent, or fetches an http(s) URL
with curl. The format comes from the file extension, else from the content, else
Markdown; for a URL the response Content-Type is tried first.

Options:
  -f, --format <NAME>  Force a format: markdown, html, rst, org, asciidoc, json, yaml, toml,
                       csv, tsv, xml, man, ipynb, epub, pdf, code (verbatim text, also: text)
  -w, --width <N>      Wrap at N columns (default: terminal width, capped at 100 except
                       for CSV and TSV tables and PDF pages)
      --color <WHEN>   auto, always or never (default: auto, honours NO_COLOR)
      --links <WHEN>   auto, always or never (default: auto, supported styled terminals only)
      --paging <WHEN>  auto, always or never (default: auto, pages when taller than the screen)
      --images <MODE>  auto, fetch or never (default: auto, local files and data: URIs only;
                       fetch also downloads http(s) images with curl)
                       (default for a URL: fetch)
      --toc            Print the document's outline (its headings) and exit
      --base <DIR|URL> Resolve relative image paths here (default: the file's folder or the URL)
  -h, --help           Show this help
  -V, --version        Show the version

URL options (curl-like, only valid with a URL):
  -H, --header <H>     Add a request header (repeatable)
  -X, --request <M>    Use another request method
  -d, --data <D>       Send data in the request body (repeatable)
  -A, --user-agent <UA> Set the User-Agent (default: mu/VERSION)
  -u, --user <U:P>     Send credentials
  -k, --insecure       Skip TLS certificate checks
  -i, --include        Show the response status and headers, then the body
  -I, --head           Show the response status and headers only
      --timeout <SECS> Give up after this long
      --curl <ARG>     Pass ARG straight to curl (repeatable)
      --no-rewrite     Fetch the URL as typed, not the raw file behind a
                       GitHub, GitLab or Gist page

Pager keys:
  j k  Down Up         scroll a line        space b  PgDn PgUp   scroll a page
  d u                   scroll half a page   g G  Home End        jump to top or bottom
  / ?                   search forward, back n N                  next, previous match
  o                     outline of headings  Esc                  clear search highlight
  h l  Left Right       scroll sideways (wide tables)
  Tab  Shift-Tab        select next, previous EPUB or webpage link
  Enter                 follow a selected link (otherwise scroll a line)
  Backspace             return from a link jump or webpage
  Left-click            follow an EPUB or webpage link; mouse wheel scrolls
  q  Ctrl-C             quit";

const VERSION: &str = env!("CARGO_PKG_VERSION");
const PROGRAM: &str = "mu";
const STDIN_PATH: &str = "-";
const STDIN_TITLE: &str = "stdin";
const ENV_NO_COLOR: &str = "NO_COLOR";
const NEEDS_CURL: &str = "opening URLs needs curl";

// Terminals that speak a native graphics protocol, read from the environment
const ENV_TERM: &str = "TERM";
const ENV_TERM_PROGRAM: &str = "TERM_PROGRAM";
const ENV_KITTY_WINDOW: &str = "KITTY_WINDOW_ID";
const ENV_TMUX: &str = "TMUX";
const KITTY_TERMS: [&str; 2] = ["xterm-kitty", "xterm-ghostty"];
const KITTY_PROGRAMS: [&str; 1] = ["ghostty"];
const ITERM_PROGRAMS: [&str; 2] = ["iTerm.app", "WezTerm"];

// A deliberately small OSC 8 allowlist, independent of native image support
const ENV_STY: &str = "STY";
const ENV_VTE_VERSION: &str = "VTE_VERSION";
const LINK_PROGRAMS: [&str; 3] = ["iTerm.app", "WezTerm", "ghostty"];
const LINK_TERMS: [&str; 2] = ["xterm-kitty", "xterm-ghostty"];
const MIN_LINK_VTE_VERSION: u32 = 5000;

// Rows kept free under the tallest image so it fits on one screen with the prompt
const IMAGE_ROW_MARGIN: usize = 2;

// Width defaults
const FALLBACK_WIDTH: usize = 80;
const MAX_AUTO_WIDTH: usize = 100;
const MIN_WIDTH: usize = 20;

// Exit codes
const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;

enum When {
    Auto,
    Always,
    Never,
}

struct Args {
    path: Option<String>,
    format: Option<Format>,
    width: Option<usize>,
    color: When,
    links: When,
    paging: When,
    // None until --images is given, so a URL can default to fetching
    images: Option<ImageMode>,
    base: Option<String>,
    request: fetch::Request,
    include: bool,
    no_rewrite: bool,
    // The first URL-only flag seen, named in the error when there is no URL
    url_flag: Option<String>,
    toc: bool,
}

// Input ready to render: one or more parts, each in its own format
#[derive(Clone)]
struct Source {
    parts: Vec<(String, Format)>,
    title: String,
    base: Option<String>,
    images: ImageMode,
    // Set for an HTTP error status, reported after the body is shown
    failure: Option<String>,
    // The file or URL's extension, naming the language of source code
    language: Option<String>,
    final_url: Option<String>,
}

enum Command {
    Render(Box<Args>),
    Help,
    Version,
}

// Run the CLI and map failures to exit codes
fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Command::Render(args)) => args,
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("{PROGRAM} {VERSION}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{PROGRAM}: {message}\n\n{USAGE}");
            return ExitCode::from(EXIT_USAGE);
        }
    };

    // Nothing to read: a bare `mu` at a prompt should explain itself, not hang
    if args.path.is_none() && io::stdin().is_terminal() {
        eprintln!("{USAGE}");
        return ExitCode::from(EXIT_USAGE);
    }

    let source = match args.path.as_deref().filter(|path| fetch::is_url(path)) {
        Some(url) => load_url(&args, url),
        None => load_file(&args),
    };
    let source = match source {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{PROGRAM}: {message}");
            return ExitCode::from(EXIT_FAILURE);
        }
    };
    let code = show(&args, &source);
    match &source.failure {
        Some(message) => {
            eprintln!("{PROGRAM}: {message}");
            ExitCode::from(EXIT_FAILURE)
        }
        None => code,
    }
}

// Characters that end a URL's path
const URL_PATH_ENDS: [char; 2] = ['?', '#'];

// The extension of a path or URL path, if it has one
fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    if let Some(language) = Format::shell_startup_language(name) {
        return Some(language.to_owned());
    }
    std::path::Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_owned)
}

impl Source {
    // Whether any part is a table that should use the full terminal width
    fn is_wide(&self) -> bool {
        self.parts.iter().any(|(_, format)| format.is_wide())
    }
}

// Read a file or stdin, detecting its format
fn load_file(args: &Args) -> Result<Source, String> {
    let file = args.path.as_deref().filter(|path| *path != STDIN_PATH);
    let label = args.path.as_deref().unwrap_or(STDIN_PATH);
    let bytes = read_input(file).map_err(|error| format!("{label}: {error}"))?;
    let format = args.format.or_else(|| file.and_then(Format::from_path));
    let (input, format) = decode(&bytes, format).map_err(|error| format!("{label}: {error}"))?;
    Ok(Source {
        parts: vec![(input, format)],
        title: file.unwrap_or(STDIN_TITLE).to_owned(),
        // A file path is fine as a base: relative images resolve against its folder
        base: args.base.clone().or_else(|| file.map(str::to_owned)),
        images: args.images.unwrap_or(ImageMode::Auto),
        failure: None,
        language: file.and_then(extension),
        final_url: None,
    })
}

// Fetch a URL with curl, choosing the body's format from the response
fn load_url(args: &Args, url: &str) -> Result<Source, String> {
    let target = (!args.no_rewrite)
        .then(|| fetch::raw_url(url))
        .flatten()
        .unwrap_or_else(|| url.to_owned());
    let request = fetch::Request {
        url: target,
        ..args.request.clone()
    };
    let response = fetch::fetch(&request, VERSION).map_err(|error| match error {
        fetch::FetchError::Missing => NEEDS_CURL.to_owned(),
        fetch::FetchError::Failed(message) => format!("{url}: {message}"),
    })?;

    let mut parts = Vec::new();
    if args.include || request.head {
        parts.push((fetch::header_table(&response), Format::Markdown));
    }
    if !request.head {
        // text/plain and other unknown types fall through to the path and the content
        let format = args
            .format
            .or_else(|| response.content_type().and_then(Format::from_media_type))
            .or_else(|| Format::from_url_path(&response.final_url));
        parts.push(decode(&response.body, format).map_err(|error| format!("{url}: {error}"))?);
    }
    Ok(Source {
        final_url: Some(response.final_url.clone()),
        parts,
        title: url.to_owned(),
        base: Some(args.base.clone().unwrap_or(response.final_url.clone())),
        images: args.images.unwrap_or(ImageMode::Fetch),
        failure: response
            .is_error()
            .then(|| format!("{url}: HTTP {}", response.status)),
        language: response
            .content_type()
            .filter(|content_type| Format::from_media_type(content_type) == Some(Format::Code))
            .map(str::to_owned)
            .or_else(|| {
                extension(
                    response
                        .final_url
                        .split(URL_PATH_ENDS)
                        .next()
                        .unwrap_or_default(),
                )
            }),
    })
}

// Join source parts, shifting each part's navigation metadata to its output lines
fn present_all(source: &Source, options: &Options) -> Rendered {
    let mut joined = Rendered::default();
    for (input, format) in &source.parts {
        let part = present_outlined(input, *format, options);
        if part.text.is_empty() {
            continue;
        }
        append_rendered(&mut joined, part);
    }
    joined
}

// Join one part and return its document-line and canonical-link offsets
fn append_rendered(joined: &mut Rendered, part: Rendered) -> (usize, usize) {
    if !joined.text.is_empty() {
        joined.text.push('\n');
    }
    let offset = joined.text.matches('\n').count();
    let link_offset = joined.links.len();
    joined
        .headings
        .extend(part.headings.into_iter().map(|mut heading| {
            heading.line += offset;
            heading
        }));
    joined
        .anchors
        .extend(part.anchors.into_iter().map(|mut anchor| {
            anchor.line += offset;
            anchor
        }));
    joined.links.extend(part.links.into_iter().map(|mut link| {
        link.line += offset;
        link
    }));
    joined.text.push_str(&part.text);
    (offset, link_offset)
}

// Shift interaction sidecars with their owning document, never through terminal strings
fn present_all_interactive(source: &Source, options: &Options) -> InteractiveRendered {
    let mut joined = InteractiveRendered::default();
    for (input, format) in &source.parts {
        let part = if *format == Format::Html
            && let Some(url) = &source.final_url
        {
            present_interactive_web(input, options, url)
        } else {
            present_interactive(input, *format, options)
        };
        if part.document.text.is_empty() {
            continue;
        }
        let (offset, link_offset) = append_rendered(&mut joined.document, part.document);
        joined
            .link_regions
            .extend(part.link_regions.into_iter().map(|mut region| {
                region.link += link_offset;
                for span in &mut region.spans {
                    span.line += offset;
                }
                region
            }));
        joined
            .images
            .extend(part.images.into_iter().map(|mut image| {
                image.line += offset;
                image
            }));
    }
    joined
}

// Render a source and page it or write it out
fn show(args: &Args, source: &Source) -> ExitCode {
    let color = resolve_color(&args.color);
    let options = Options {
        links: resolve_links(&args.links, color),
        images: resolve_images(source.images, source.base.clone()),
        language: source.language.clone(),
        ..Options::new(resolve_width(args.width, source.is_wide()), color)
    };

    // The outline only needs headings, so images stay off and nothing is fetched for them
    if args.toc {
        let mut plain = options.clone();
        plain.images.mode = ImageMode::Never;
        plain.links = false;
        return write_out(&outline(&present_all(source, &plain).headings, &options));
    }

    // Keep fallback text and trusted pixel assets separate until the pager owns them
    let protocol = native_protocol();
    let mut interactive = options.clone();
    if color && protocol == Protocol::Kitty {
        interactive.images.protocol = Protocol::Kitty;
    }
    let rendered = present_all_interactive(source, &interactive);

    // Page when wanted and the terminal can be taken over, otherwise fall through to a plain write
    if should_page(&args.paging, &rendered.document.text)
        && let Ok(session) = pager::Session::open()
    {
        if source.final_url.is_some()
            && source.parts.len() == 1
            && source.parts[0].1 == Format::Html
        {
            return navigate_web(args, source, interactive, rendered, session);
        }
        // The render above already used this geometry, so the pager need not repeat it
        let mut previous = term::size();
        let mut relayout = |size: term::Size| {
            if previous == Some(size) {
                return None;
            }
            previous = Some(size);
            let mut next = interactive.clone();
            next.width = args.width.map_or_else(
                || auto_width(size.columns, source.is_wide()),
                |width| width.max(MIN_WIDTH),
            );
            next.images = images_for_size(source.images, source.base.clone(), Some(size));
            next.images.protocol = interactive.images.protocol;
            Some(present_all_interactive(source, &next))
        };
        return match session.run(&source.title, rendered, &mut relayout) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{PROGRAM}: {error}");
                ExitCode::from(EXIT_FAILURE)
            }
        };
    }

    // Straight to the terminal, a native graphics protocol draws sharper pictures
    let output = if protocol != Protocol::HalfBlock && options.images.mode != ImageMode::Never {
        let mut native = options.clone();
        native.images.protocol = protocol;
        present_all(source, &native).text
    } else {
        rendered.document.text
    };

    write_out(&output)
}

fn url_fragment(url: &str) -> Option<&str> {
    url.split_once('#').map(|(_, fragment)| fragment)
}

fn decode_fragment(fragment: &str) -> Option<String> {
    let bytes = fragment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                decoded.push(value);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(decoded).ok()
}

const NAVIGATION_TIMEOUT_SECONDS: &str = "15";
const NAVIGATION_RESPONSE_LIMIT: u64 = 4 * 1024 * 1024;
const NAVIGATION_STDERR_LIMIT: u64 = 64 * 1024;
const NAVIGATION_CACHE_LIMIT: usize = 16 * 1024 * 1024;
const NAVIGATION_HISTORY_LIMIT: usize = 64;

// Count all owned strings, including URL metadata, not just document text.
fn source_bytes(source: &Source) -> usize {
    source
        .parts
        .iter()
        .map(|(text, _)| text.len())
        .sum::<usize>()
        .saturating_add(source.title.len())
        .saturating_add(source.base.as_ref().map_or(0, String::len))
        .saturating_add(source.failure.as_ref().map_or(0, String::len))
        .saturating_add(source.language.as_ref().map_or(0, String::len))
        .saturating_add(source.final_url.as_ref().map_or(0, String::len))
}

fn cache_page(pages: &mut Vec<(Source, pager::PageView)>, page: Source, view: pager::PageView) {
    let bytes = source_bytes(&page);
    // An oversized initial page is still displayed, but cannot be cached.
    if bytes > NAVIGATION_CACHE_LIMIT {
        pages.clear();
        return;
    }
    let mut total = pages
        .iter()
        .map(|(source, _)| source_bytes(source))
        .sum::<usize>();
    while !pages.is_empty()
        && (pages.len() >= NAVIGATION_HISTORY_LIMIT || total > NAVIGATION_CACHE_LIMIT - bytes)
    {
        total -= source_bytes(&pages.remove(0).0);
    }
    pages.push((page, view));
}

// Follow links with a fresh curl process: no command-line request options or curlrc.
// curl enforces the username prohibition for every redirect, before connecting.
fn fetch_navigation(url: &str) -> Result<Source, String> {
    use std::process::{Command, Stdio};
    let request = fetch::Request {
        url: url.to_owned(),
        timeout: Some(NAVIGATION_TIMEOUT_SECONDS.to_owned()),
        ..Default::default()
    };
    let mut args = vec![
        "-q".to_owned(),
        "--globoff".to_owned(),
        "--disallow-username-in-url".to_owned(),
    ];
    args.extend(fetch::curl_args(&request, VERSION));
    let mut child = Command::new("curl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Navigation failed")?;
    // Drain stderr concurrently so neither pipe can block curl. Retain only a
    // bounded prefix; errors and final URL are never displayed verbatim.
    let stderr = child.stderr.take().ok_or("Navigation failed")?;
    let stderr_reader = std::thread::spawn(move || {
        let mut stderr = stderr;
        let mut bytes = Vec::new();
        let result = stderr
            .by_ref()
            .take(NAVIGATION_STDERR_LIMIT + 1)
            .read_to_end(&mut bytes);
        let _ = io::copy(&mut stderr, &mut io::sink());
        result.map(|_| bytes)
    });
    let mut stdout = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("Navigation failed")?
        .take(NAVIGATION_RESPONSE_LIMIT + 1)
        .read_to_end(&mut stdout);
    if read.is_err() || stdout.len() as u64 > NAVIGATION_RESPONSE_LIMIT {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| "Navigation failed")?;
    let stderr = stderr_reader
        .join()
        .map_err(|_| "Navigation failed")?
        .map_err(|_| "Navigation failed")?;
    if read.is_err()
        || stdout.len() as u64 > NAVIGATION_RESPONSE_LIMIT
        || stderr.len() as u64 > NAVIGATION_STDERR_LIMIT
        || !status.success()
    {
        return Err("Navigation failed".into());
    }
    let final_url = String::from_utf8_lossy(&stderr)
        .lines()
        .find_map(|line| line.strip_prefix("mu-final-url:"))
        .filter(|url| !url.is_empty())
        .ok_or("Navigation failed")?
        .to_owned();
    let response = fetch::parse_response(&stdout);
    if response.status < 200 || response.status >= 400 {
        return Err("Navigation failed".into());
    }
    let format = response
        .content_type()
        .and_then(Format::from_media_type)
        .or_else(|| Format::from_url_path(&final_url));
    let (input, format) = decode(&response.body, format).map_err(|_| "Navigation failed")?;
    if input.len() as u64 > NAVIGATION_RESPONSE_LIMIT {
        return Err("Navigation failed".into());
    }
    Ok(Source {
        parts: vec![(input, format)],
        title: final_url.clone(),
        base: Some(final_url.clone()),
        images: ImageMode::Never,
        failure: None,
        language: extension(&final_url),
        final_url: Some(final_url),
    })
}

fn navigate_web(
    args: &Args,
    initial: &Source,
    options: Options,
    rendered: InteractiveRendered,
    mut session: pager::Session,
) -> ExitCode {
    // Keep rendered source in memory: Back never repeats the original credentialed request.
    let mut pages: Vec<(Source, pager::PageView)> = Vec::new();
    let mut current = Source {
        parts: initial.parts.clone(),
        title: initial.title.clone(),
        base: initial.base.clone(),
        images: initial.images,
        failure: None,
        language: initial.language.clone(),
        final_url: initial.final_url.clone(),
    };
    let mut view = None;
    let mut first = Some(rendered);
    let mut failed = false;
    let mut fragment = initial
        .final_url
        .as_deref()
        .and_then(url_fragment)
        .map(str::to_owned);
    loop {
        let mut page_options = options.clone();
        page_options.images = resolve_images(current.images, current.base.clone());
        page_options.images.protocol = options.images.protocol;
        page_options.language = current.language.clone();
        let size = session.size();
        page_options.width = args.width.map_or_else(
            || auto_width(size.columns, current.is_wide()),
            |width| width.max(MIN_WIDTH),
        );
        page_options.images = images_for_size(current.images, current.base.clone(), Some(size));
        page_options.images.protocol = options.images.protocol;
        let rendered = first
            .take()
            .unwrap_or_else(|| present_all_interactive(&current, &page_options));
        if let Some(id) = fragment.take().and_then(|id| decode_fragment(&id))
            && let Some(anchor) = rendered
                .document
                .anchors
                .iter()
                .find(|anchor| anchor.id == id)
        {
            view = Some(pager::PageView {
                top: anchor.line,
                left: 0,
            });
        }
        let mut previous = Some(size);
        let mut relayout = |size: term::Size| {
            if previous == Some(size) {
                return None;
            }
            previous = Some(size);
            let mut next = page_options.clone();
            next.width = args.width.map_or_else(
                || auto_width(size.columns, current.is_wide()),
                |width| width.max(MIN_WIDTH),
            );
            next.images = images_for_size(current.images, current.base.clone(), Some(size));
            next.images.protocol = page_options.images.protocol;
            Some(present_all_interactive(&current, &next))
        };
        let anchor_ids: Vec<String> = rendered
            .document
            .anchors
            .iter()
            .map(|anchor| anchor.id.clone())
            .collect();
        let title = if failed {
            "Navigation failed"
        } else {
            &current.title
        };
        let request =
            match session.run_navigation(title, rendered, &mut relayout, view, !pages.is_empty()) {
                Ok(Some(request)) => request,
                Ok(None) => return ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{PROGRAM}: {error}");
                    return ExitCode::from(EXIT_FAILURE);
                }
            };
        view = Some(request.view);
        failed = false;
        if request.url.is_empty() {
            if let Some((previous, previous_view)) = pages.pop() {
                current = previous;
                view = Some(previous_view);
            }
            continue;
        }
        if let Some((target_page, raw_fragment)) = request.url.split_once('#')
            && current
                .final_url
                .as_deref()
                .is_some_and(|url| url.split('#').next() == Some(target_page))
        {
            if raw_fragment.is_empty() {
                cache_page(&mut pages, current.clone(), request.view);
                view = Some(pager::PageView { top: 0, left: 0 });
            } else if decode_fragment(raw_fragment).is_some_and(|id| anchor_ids.contains(&id)) {
                fragment = Some(raw_fragment.to_owned());
                cache_page(&mut pages, current.clone(), request.view);
            }
            continue;
        }
        let next = fetch_navigation(&request.url);
        if let Err(error) = session.discard_pending_input() {
            eprintln!("{PROGRAM}: {error}");
            return ExitCode::from(EXIT_FAILURE);
        }
        match next {
            Ok(next) => {
                cache_page(&mut pages, current, request.view);
                fragment = next
                    .final_url
                    .as_deref()
                    .and_then(url_fragment)
                    .map(str::to_owned);
                current = next;
                view = None;
            }
            Err(_) => failed = true,
        }
    }
}

// Write output to stdout in one call, treating a closed pipe as success
fn write_out(output: &str) -> ExitCode {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(output.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{PROGRAM}: {error}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

// Parse command-line arguments into a command
fn parse_args(mut raw: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut args = Args {
        path: None,
        format: None,
        width: None,
        color: When::Auto,
        links: When::Auto,
        paging: When::Auto,
        images: None,
        base: None,
        toc: false,
        request: fetch::Request::default(),
        include: false,
        no_rewrite: false,
        url_flag: None,
    };
    while let Some(arg) = raw.next() {
        let (flag, inline_value) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(value.to_owned()))
            }
            _ => (arg.clone(), None),
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "-f" | "--format" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--format needs a value")?;
                let format =
                    Format::from_name(&value).ok_or(format!("unknown format '{value}'"))?;
                args.format = Some(format);
            }
            "-w" | "--width" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--width needs a value")?;
                let width = value
                    .parse()
                    .map_err(|_| format!("invalid width '{value}'"))?;
                args.width = Some(width);
            }
            "--color" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--color needs a value")?;
                args.color = parse_when(&value).ok_or(format!("invalid color mode '{value}'"))?;
            }
            "--paging" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--paging needs a value")?;
                args.paging = parse_when(&value).ok_or(format!("invalid paging mode '{value}'"))?;
            }
            "--links" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--links needs a value")?;
                args.links = parse_when(&value).ok_or(format!("invalid links mode '{value}'"))?;
            }
            "--images" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--images needs a value")?;
                args.images =
                    Some(parse_image_mode(&value).ok_or(format!("invalid images mode '{value}'"))?);
            }
            "--toc" => args.toc = true,
            "--base" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or("--base needs a value")?;
                args.base = Some(value);
            }
            "-H" | "--header" | "-X" | "--request" | "-d" | "--data" | "-A" | "--user-agent"
            | "-u" | "--user" | "--timeout" | "--curl" => {
                let value = inline_value
                    .or_else(|| raw.next())
                    .ok_or(format!("{flag} needs a value"))?;
                let request = &mut args.request;
                match flag.as_str() {
                    "-H" | "--header" => request.headers.push(value),
                    "-X" | "--request" => request.method = Some(value),
                    "-d" | "--data" => request.data.push(value),
                    "-A" | "--user-agent" => request.user_agent = Some(value),
                    "-u" | "--user" => request.user = Some(value),
                    "--timeout" => request.timeout = Some(value),
                    _ => request.extra.push(value),
                }
                args.url_flag.get_or_insert(flag);
            }
            "-k" | "--insecure" | "-i" | "--include" | "-I" | "--head" | "--no-rewrite" => {
                match flag.as_str() {
                    "-k" | "--insecure" => args.request.insecure = true,
                    "-i" | "--include" => args.include = true,
                    "-I" | "--head" => args.request.head = true,
                    _ => args.no_rewrite = true,
                }
                args.url_flag.get_or_insert(flag);
            }
            _ if arg != STDIN_PATH && arg.starts_with('-') => {
                return Err(format!("unknown option '{arg}'"));
            }
            _ if args.path.is_some() => return Err(format!("unexpected argument '{arg}'")),
            _ => args.path = Some(arg),
        }
    }
    let has_url = args.path.as_deref().is_some_and(fetch::is_url);
    if let (Some(flag), false) = (&args.url_flag, has_url) {
        return Err(format!("{flag} only works with a URL"));
    }
    Ok(Command::Render(Box::new(args)))
}

// Parse an --images value
fn parse_image_mode(value: &str) -> Option<ImageMode> {
    match value {
        "auto" => Some(ImageMode::Auto),
        "fetch" => Some(ImageMode::Fetch),
        "never" => Some(ImageMode::Never),
        _ => None,
    }
}

// Build image settings from the mode, base and the terminal's cell geometry, half-blocks by default
fn resolve_images(mode: ImageMode, base: Option<String>) -> ImageOptions {
    images_for_size(mode, base, term::size())
}

// Refit images for full geometry, including height-only and cell-pixel changes
fn images_for_size(
    mode: ImageMode,
    base: Option<String>,
    size: Option<term::Size>,
) -> ImageOptions {
    let cell = size
        .and_then(|size| {
            let (width, height) = size.pixels?;
            let cell = CellSize {
                width: u32::try_from(width / size.columns).ok()?,
                height: u32::try_from(height / size.rows).ok()?,
            };
            (cell.width > 0 && cell.height > 0).then_some(cell)
        })
        .unwrap_or_default();
    ImageOptions {
        mode,
        base,
        cell,
        protocol: Protocol::HalfBlock,
        max_rows: size.map(|size| size.rows.saturating_sub(IMAGE_ROW_MARGIN).max(1)),
    }
}

// Pick a native graphics protocol when stdout is a terminal known to support one
fn native_protocol() -> Protocol {
    let env = |key: &str| std::env::var(key).unwrap_or_default();
    // Inside tmux the escapes would need passthrough wrapping, so stay with half-blocks
    if !io::stdout().is_terminal()
        || std::env::var_os(ENV_TMUX).is_some()
        || std::env::var_os(ENV_STY).is_some()
    {
        return Protocol::HalfBlock;
    }
    let term = env(ENV_TERM);
    if term == "dumb" || term.starts_with("screen") || term.starts_with("tmux") {
        return Protocol::HalfBlock;
    }
    let program = env(ENV_TERM_PROGRAM);
    if std::env::var_os(ENV_KITTY_WINDOW).is_some()
        || KITTY_TERMS.contains(&term.as_str())
        || KITTY_PROGRAMS.contains(&program.as_str())
    {
        Protocol::Kitty
    } else if ITERM_PROGRAMS.contains(&program.as_str()) {
        Protocol::Iterm
    } else {
        Protocol::HalfBlock
    }
}

// Parse an auto/always/never value
fn parse_when(value: &str) -> Option<When> {
    match value {
        "auto" => Some(When::Auto),
        "always" => Some(When::Always),
        "never" => Some(When::Never),
        _ => None,
    }
}

// Read the whole document's bytes from a file, or stdin when no path is given
fn read_input(path: Option<&str>) -> io::Result<Vec<u8>> {
    match path {
        Some(path) => fs::read(path),
        None => {
            let mut bytes = Vec::new();
            io::stdin().lock().read_to_end(&mut bytes)?;
            Ok(bytes)
        }
    }
}

// Settle the format from what is known, then magic bytes, then the text, and convert the bytes
fn decode(bytes: &[u8], known: Option<Format>) -> Result<(String, Format), String> {
    let format = known.or_else(|| sniff_bytes(bytes));
    // Tolerate stray invalid bytes rather than refusing the file
    let text = extract(bytes, format.unwrap_or(Format::Markdown))?;
    let format = format.unwrap_or_else(|| sniff(&text));
    Ok((text, format))
}

// Choose the wrap width from the flag or the terminal
fn resolve_width(requested: Option<usize>, wide: bool) -> usize {
    match requested {
        Some(width) => width.max(MIN_WIDTH),
        None => term::size().map_or(FALLBACK_WIDTH, |size| auto_width(size.columns, wide)),
    }
}

// Fit the default width to a terminal: full width up to a readable cap, or all of it for tables
fn auto_width(columns: usize, wide: bool) -> usize {
    let cap = if wide { usize::MAX } else { MAX_AUTO_WIDTH };
    columns.clamp(MIN_WIDTH, cap)
}

// Decide whether output goes through the built-in pager
fn should_page(mode: &When, output: &str) -> bool {
    if !io::stdout().is_terminal() {
        return false;
    }
    match mode {
        When::Never => false,
        When::Always => true,
        // Like `less -F`: only page when the output would push the prompt off screen
        When::Auto => term::size()
            .is_some_and(|size| output.lines().nth(size.rows.saturating_sub(1)).is_some()),
    }
}

// Decide whether to emit ANSI styling
fn resolve_color(mode: &When) -> bool {
    match mode {
        When::Always => true,
        When::Never => false,
        When::Auto => {
            let no_color = std::env::var_os(ENV_NO_COLOR).is_some_and(|value| !value.is_empty());
            !no_color && io::stdout().is_terminal()
        }
    }
}

// Explicit links are independent of SGR; auto additionally requires a known direct terminal.
fn resolve_links(mode: &When, color: bool) -> bool {
    match mode {
        When::Always => true,
        When::Never => false,
        When::Auto => color && io::stdout().is_terminal() && supports_links(),
    }
}

// Environment evidence is only a conservative heuristic, never a capability handshake.
// OSC 8 support: iTerm2's escape-code docs, WezTerm's hyperlinks recipe, Ghostty's
// external-protocol docs, and kitty's allow_hyperlinks documentation.
// VTE 0.50.0's NEWS records hyperlinks; src/pty.cc defines its numeric VTE_VERSION.
// Do not query the terminal or spawn a detector, and do not trust outer-terminal
// markers through uncertain multiplexer paths.
fn supports_links() -> bool {
    if std::env::var_os(ENV_TMUX).is_some() || std::env::var_os(ENV_STY).is_some() {
        return false;
    }
    let term = std::env::var(ENV_TERM).unwrap_or_default();
    if term == "dumb" || term.starts_with("screen") || term.starts_with("tmux") {
        return false;
    }
    let program = std::env::var(ENV_TERM_PROGRAM).unwrap_or_default();
    if LINK_TERMS.contains(&term.as_str()) || LINK_PROGRAMS.contains(&program.as_str()) {
        return true;
    }
    std::env::var(ENV_VTE_VERSION).is_ok_and(|value| {
        !value.is_empty()
            && value.bytes().all(|byte| byte.is_ascii_digit())
            && value
                .parse::<u32>()
                .is_ok_and(|version| version >= MIN_LINK_VTE_VERSION)
    })
}

#[cfg(test)]
#[path = "main/navigation_tests.rs"]
mod navigation_tests;
