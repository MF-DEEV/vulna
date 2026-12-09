// Vulna adds this script to pages it serves for the panel's Device view. It
// tells the panel which address the page is on, so the panel's address bar
// follows the app around.
(() => {
  if (window.parent === window) return;
  const report = () => {
    window.parent.postMessage({ type: "vulna:frame", href: location.href }, "*");
  };
  if ("navigation" in window) {
    window.navigation.addEventListener("currententrychange", report);
  } else {
    for (const name of ["pushState", "replaceState"]) {
      const original = history[name];
      history[name] = function (...args) {
        const result = original.apply(this, args);
        report();
        return result;
      };
    }
    window.addEventListener("popstate", report);
    window.addEventListener("hashchange", report);
  }
  report();
})();
