import "./style.css";

// A desktop pin should not instantiate another history controller, search
// index, settings form, or clipboard listeners for every open clip.
const params = new URLSearchParams(location.search);
if (params.get("pane") === "desktop-pin") {
  document.body.dataset.pane = "desktop-pin";
  void Promise.all([import("./desktop-pin"), import("./i18n")]).then(([pin, i18n]) => {
    i18n.installLocalization();
    return pin.initializeDesktopPin();
  });
} else if (params.get("pane") === "help") {
  document.body.dataset.pane = "help";
  void import("./help").then(({ initializeHelp }) => initializeHelp());
} else {
  void import("./main");
}
