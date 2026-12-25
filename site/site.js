// Points the download links at the newest release that has each file.
// releases.json is written when the page is published (see
// .github/workflows/pages.yml); GitHub's live list then replaces it.
// Every release is a pre-release, which /releases/latest leaves out.
const REPO = "gume-app/gume";
const FILES = {
  windows: [/-windows-x86_64-setup\.exe$/, /-windows-x86_64\.zip$/],
  macos: [/-macos-universal\.dmg$/, /-macos-universal\.zip$/],
  linux: [/-linux-x86_64\.tar\.gz$/],
  android: [/-android\.apk$/],
};
const english = document.documentElement.lang === "en";
const saved = (() => { try { return localStorage; } catch { return {}; } })();

// The Portuguese page is the front door: others go on to the English one,
// unless they chose a language before.
if (!english && !saved.lang && !navigator.language.toLowerCase().startsWith("pt")) {
  location.replace("en.html" + location.hash);
}
document.querySelector("[data-lang]").addEventListener("click", (event) => {
  try { saved.lang = event.currentTarget.dataset.lang; } catch {}
});

function visitorSystem() {
  const agent = navigator.userAgent;
  if (/Android/.test(agent)) return "android";
  if (/iPhone|iPad/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1)) return null;
  if (/Windows/.test(agent)) return "windows";
  if (/Mac/.test(agent)) return "macos";
  if (/Linux/.test(agent)) return "linux";
  return null;
}
const NAMES = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android" };
const mine = visitorSystem();
const get = document.getElementById("get");
if (mine) {
  const row = document.querySelector(`[data-os=${mine}]`);
  row.classList.add("mine");
  row.parentElement.prepend(row);
  document.querySelector(`[data-for=${mine}]`).open = true;
  get.textContent = `${english ? "Download for" : "Baixar para"} ${NAMES[mine]}`;
  document.getElementById("store").hidden = mine !== "windows";
}

const number = (tag) => tag.replace("desktop-v", "").split(".").map(Number);
const newestFirst = (a, b) => {
  const [x, y] = [number(a.tag_name), number(b.tag_name)];
  return y[0] - x[0] || y[1] - x[1] || y[2] - x[2];
};
const about = Object.fromEntries(Object.keys(FILES).map((os) => [os, document.querySelector(`[data-os=${os}] .meta`).textContent]));
let releases = [];

function show() {
  for (const [os, patterns] of Object.entries(FILES)) {
    const row = document.querySelector(`[data-os=${os}]`);
    const links = [row.querySelector(".main"), row.querySelector(".alt")];
    patterns.forEach((pattern, index) => {
      for (const release of releases) {
        const file = release.assets.find((asset) => pattern.test(asset.name));
        if (!file) continue;
        links[index].href = file.browser_download_url;
        if (index === 0) {
          const text = `${release.tag_name.replace("desktop-v", "")}, ${Math.round(file.size / 1e6)}\u00a0MB`;
          row.querySelector(".meta").textContent = `${about[os]}. ${english ? "Version" : "Versão"} ${text}`;
          if (os === mine) {
            get.href = file.browser_download_url;
            document.getElementById("version").textContent = `${english ? "Version" : "Versão"} ${text}`;
          }
        }
        break;
      }
    });
  }
}

function use(list) {
  const found = list.filter((r) => !r.draft && /^desktop-v\d+\.\d+\.\d+$/.test(r.tag_name) && r.assets.length).sort(newestFirst);
  // A release still uploading or a failed answer never replaces a good list.
  if (!found.length || (releases.length && newestFirst(found[0], releases[0]) > 0)) return;
  releases = found;
  show();
}
const load = (url) => fetch(url).then((answer) => (answer.ok ? answer.json() : Promise.reject(answer.status)));
load("releases.json").then(use).catch(() => {});
load(`https://api.github.com/repos/${REPO}/releases?per_page=100`).then(use).catch(() => {});

// The pauses one can cut on the page.
const box = document.getElementById("try");
const button = box.querySelector("button");
button.addEventListener("click", () => {
  const done = box.querySelector(".lane").classList.toggle("done");
  box.querySelector(".said").classList.toggle("done", done);
  button.textContent = done ? box.dataset.after : box.dataset.before;
  box.querySelector(".time b").textContent = done ? box.dataset.t1 : box.dataset.t0;
  box.querySelector(".time span").textContent = done ? box.dataset.n1 : box.dataset.n0;
});
