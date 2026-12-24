// Fills the download links with the newest release that has each file.
// releases.json is written when the page is published (see
// .github/workflows/pages.yml); GitHub's live list then replaces it.
// Every release is a pre-release, which /releases/latest leaves out.
const REPO = "St3rbenK/OpenCut";
const FILES = {
  windows: [/-windows-x86_64-setup\.exe$/, /-windows-x86_64\.zip$/],
  macos: [/-macos-universal\.dmg$/, /-macos-universal\.zip$/],
  linux: [/-linux-x86_64\.tar\.gz$/],
  android: [/-android\.apk$/],
};
const EN = {
  skip: "Go to downloads", source: "Source on GitHub", title: "Edit your videos on your own computer.",
  lead: "Cut, caption, adjust color and export up to 4K. Free, no account, open source.",
  download: "Download", seeAll: "See every version",
  winGet: "Download for Windows", winNeeds: "Windows 10 or 11, 64-bit", winAlt: "Portable version (.zip)",
  macGet: "Download for macOS", macNeeds: "macOS 11 or newer, Apple silicon and Intel", macAlt: "Just the app (.zip)",
  linGet: "Download for Linux", linNeeds: "64-bit, glibc 2.35 or newer, Vulkan",
  andGet: "Download the Android preview", andNeeds: "Android 10 or newer, still being tested",
  shotAlt: "OpenCut Desktop with a project open: a mountain sunset in the preview, the settings panel, and a timeline with video, music, a title and captions.",
  features: "What you can do",
  f1: "Automatic captions", f1d: "In 30 languages, from one track, one clip or everything. Speech recognition runs on your computer; the audio is not sent to anyone.",
  f2: "Many tracks", f2d: "Layer videos and photos, with music and narration on their own tracks. One click separates a video's sound.",
  f3: "Color and cutouts", f3d: "21 filters, 13 effects, masks, crop, keyframes, and green or blue screen removal.",
  f4: "Pace", f4d: "Speed from 0.25× to 4× without changing the voice's pitch, freeze frames, transitions, and music that dips when someone speaks.",
  f5: "Text in bulk", f5d: "16 ready-made looks, animations, and the spoken word highlighted. Restyle several captions at once. Imports and exports .srt.",
  f6: "Ready to post", f6d: "16:9, 9:16, 1:1, 4:5 and 4:3, exported as MP4, GIF or sound only, with the expected file size.",
  install: "The first time you open it", unsigned: "The installers are not signed yet, so your system will show a warning.",
  winHow: "In the SmartScreen warning, choose “More info”, then “Run anyway”. No administrator rights needed.",
  macHow: "Open the .dmg and drag OpenCut onto Applications. If macOS blocks it, run this in Terminal:",
  linHow: "Unpack the file and run the installer inside the OpenCut folder. It adds the app to your menu, for your user only. The first export downloads the OpenH264 codec provided by Cisco.",
  andHow: "This is a preview: exporting is still being tested on some phones. To install a newer version you will have to uninstall the old one, which deletes the app's projects.",
  english: "The app's interface is in English.",
  fork: 'An independent project that started from the code of <a href="https://github.com/OpenCut-app/OpenCut">OpenCut-app/OpenCut</a>. Not affiliated with it.',
  license: "MIT license", issues: "Report a problem", privacy: "Privacy",
};

const texts = [...document.querySelectorAll("[data-t]")];
const PT = Object.fromEntries(texts.map((el) => [el.dataset.t, el.innerHTML]));
const shot = document.querySelector("[data-t-alt]");
PT.shotAlt = shot.alt;
const titles = { pt: document.title, en: "OpenCut Desktop: free video editor for Windows, macOS and Linux" };
let lang = "pt";
let releases = [];

const number = (tag) => tag.replace("desktop-v", "").split(".").map(Number);
const newestFirst = (a, b) => {
  const [x, y] = [number(a.tag_name), number(b.tag_name)];
  return y[0] - x[0] || y[1] - x[1] || y[2] - x[2];
};

function newest(pattern) {
  for (const release of releases) {
    const file = release.assets.find((asset) => pattern.test(asset.name));
    if (file) return { file, version: release.tag_name.replace("desktop-v", "") };
  }
}

function show() {
  const words = lang === "en" ? EN : PT;
  document.documentElement.lang = lang === "en" ? "en" : "pt-BR";
  document.title = titles[lang];
  for (const el of texts) el.innerHTML = words[el.dataset.t];
  shot.alt = words.shotAlt;
  const button = document.getElementById("lang");
  button.textContent = lang === "en" ? "Português" : "English";
  button.lang = lang === "en" ? "pt-BR" : "en";
  if (!releases.length) return;

  const locale = lang === "en" ? "en" : "pt-BR";
  for (const [os, patterns] of Object.entries(FILES)) {
    const row = document.querySelector(`[data-os=${os}]`);
    const links = [row.querySelector(".clip"), row.querySelector(".alt")];
    patterns.forEach((pattern, index) => {
      const found = newest(pattern);
      if (!found) return;
      links[index].href = found.file.browser_download_url;
      links[index].hidden = false;
      if (index === 0) {
        const size = (found.file.size / 1e6).toLocaleString(locale, { maximumFractionDigits: 0 });
        row.querySelector(".meta").textContent += ` · ${found.version} · ${size}\u00a0MB`;
      }
    });
    // Nothing built for this system yet.
    if (!newest(patterns[0])) row.querySelector(".meta").textContent = lang === "en" ? "Coming soon" : "Em breve";
  }
  const latest = releases[0];
  const date = new Date(latest.published_at).toLocaleDateString(locale, { day: "numeric", month: "long", year: "numeric" });
  const line = document.getElementById("version");
  const link = Object.assign(document.createElement("a"), { href: latest.html_url });
  link.textContent = lang === "en" ? "what's new" : "ver novidades";
  line.replaceChildren(`${lang === "en" ? "Version" : "Versão"} ${latest.tag_name.replace("desktop-v", "")}, ${date} · `, link);
}

function use(list) {
  const found = list.filter((r) => !r.draft && /^desktop-v\d+\.\d+\.\d+$/.test(r.tag_name) && r.assets.length).sort(newestFirst);
  // A release still uploading or a failed answer never replaces a good list.
  if (!found.length || (releases.length && newestFirst(found[0], releases[0]) > 0)) return;
  releases = found;
  show();
}

function visitorSystem() {
  const agent = navigator.userAgent;
  if (/Android/.test(agent)) return "android";
  if (/iPhone|iPad/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1)) return null;
  if (/Windows/.test(agent)) return "windows";
  if (/Mac/.test(agent)) return "macos";
  if (/Linux/.test(agent)) return "linux";
  return null;
}

const mine = visitorSystem();
if (mine) {
  const row = document.querySelector(`[data-os=${mine}]`);
  row.classList.add("mine");
  row.parentElement.prepend(row);
  document.querySelector(`[data-for=${mine}]`).open = true;
}

const wanted = new URLSearchParams(location.search).get("lang") ?? navigator.language;
if (!wanted.toLowerCase().startsWith("pt")) lang = "en";
document.getElementById("lang").addEventListener("click", () => {
  lang = lang === "en" ? "pt" : "en";
  show();
});
show();

const get = (url) => fetch(url).then((answer) => (answer.ok ? answer.json() : Promise.reject(answer.status)));
get("releases.json").then(use).catch(() => {});
get(`https://api.github.com/repos/${REPO}/releases?per_page=100`).then(use).catch(() => {});
