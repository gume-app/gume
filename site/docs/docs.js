// Search, the current topic in the list, and the language one chose.
const sections = [...document.querySelectorAll(".page section")];
const links = new Map([...document.querySelectorAll(".toc a")].map((link) => [link.hash.slice(1), link]));
const plain = (text) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
const words = new Map(sections.map((section) => [section, plain(section.textContent)]));

document.querySelector(".toc input").addEventListener("input", (event) => {
  const wanted = plain(event.target.value).split(/\s+/).filter(Boolean);
  let found = 0;
  for (const section of sections) {
    const has = wanted.every((word) => words.get(section).includes(word));
    section.hidden = links.get(section.id).hidden = !has;
    found += has;
  }
  document.querySelector(".none").hidden = found > 0;
});

function mark() {
  const seen = sections.filter((section) => !section.hidden);
  const now = seen.findLast((section) => section.getBoundingClientRect().top < innerHeight / 3) ?? seen[0];
  for (const [id, link] of links) link.classList.toggle("on", id === now?.id);
}
addEventListener("scroll", mark, { passive: true });
mark();
if (matchMedia("(max-width:860px)").matches) document.querySelector(".toc details").open = false;

document.querySelector("[data-lang]").addEventListener("click", (event) => {
  try { localStorage.lang = event.currentTarget.dataset.lang; } catch {}
});
