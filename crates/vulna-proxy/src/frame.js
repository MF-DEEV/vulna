// Vulna adds this script to pages it serves for the panel's Device view. It
// tells the panel which address the page is on, so the panel's address bar
// follows the app around.
(() => {
  if (window.parent === window) return;
  // Only pages on the panel's port may frame this one, so the parent is the
  // panel; name its origin where the browser tells it.
  const parent = location.ancestorOrigins?.[0] ?? "*";
  const report = () => {
    window.parent.postMessage({ type: "vulna:frame", href: location.href }, parent);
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
  window.addEventListener("load", report);
  report();
})();
