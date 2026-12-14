// Add the public URLs here when each service is ready.
const destinations = {
  itch: { url: "", pending: "The itch.io download page is coming soon." },
  github: { url: "https://github.com/zerfystudios/MUSBRY", pending: "The public GitHub repository is coming soon." },
  discord: { url: "", pending: "The Discord invite is coming soon." },
};

const availability = document.querySelector("#availability");
for (const button of document.querySelectorAll("[data-destination]")) {
  const destination = destinations[button.dataset.destination];
  if (destination.url) {
    const link = document.createElement("a");
    link.href = destination.url;
    link.className = button.className;
    link.append(...button.childNodes);
    button.replaceWith(link);
  } else {
    button.addEventListener("click", () => {
      availability.textContent = destination.pending;
    });
  }
}

const studioViews = {
  arrangement: {
    src: "assets/arrangement.png",
    alt: "MUSBRY showing the Night Drive demo arranged across four instrument tracks.",
    caption: "Arrange audio and MIDI clips on the timeline.",
    session: "Night Drive",
    sessionType: "demo session",
  },
  vocal: {
    src: "assets/vocal.png",
    alt: "MUSBRY with an audio clip selected and the OpenTune pitch controls open.",
    caption: "Set the key, correction strength, and retune speed in OpenTune.",
    session: "OpenTune",
    sessionType: "vocal preview",
  },
  mixer: {
    src: "assets/mixer.png",
    alt: "The MUSBRY Mix console playing four Night Drive tracks with the master stereo meter active.",
    caption: "Balance levels, pan tracks, and check the master output.",
    session: "Night Drive",
    sessionType: "demo session",
  },
};

const tabs = [...document.querySelectorAll("[role='tab']")];
const panel = document.querySelector("#studio-panel");
const image = document.querySelector("#studio-image");
const caption = document.querySelector("#studio-caption");
const sessionTitle = document.querySelector("#session-title");
const sessionType = document.querySelector("#session-type");

function selectView(active) {
  const view = studioViews[active.dataset.view];
  for (const tab of tabs) {
    tab.setAttribute("aria-selected", String(tab === active));
    tab.tabIndex = tab === active ? 0 : -1;
  }
  panel.setAttribute("aria-labelledby", active.id);
  image.src = view.src;
  image.alt = view.alt;
  caption.textContent = view.caption;
  sessionTitle.textContent = view.session;
  sessionType.textContent = view.sessionType;
}

for (const [index, tab] of tabs.entries()) {
  tab.addEventListener("click", () => selectView(tab));
  tab.addEventListener("keydown", (event) => {
    let next;
    if (event.key === "ArrowRight") next = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft") next = (index + tabs.length - 1) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    else return;
    event.preventDefault();
    selectView(tabs[next]);
    tabs[next].focus();
  });
}
