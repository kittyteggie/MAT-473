// Prueba el ciclo de vida del feed sin navegador ni peticiones de red.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const source = readFileSync(join(__dirname, "../static/reels.js"), "utf8");

function feed() {
  let frame, resolve;
  const calls = [];
  const request = new Promise((done) => { resolve = done; });
  const element = () => ({
    classList: { add() {} }, append() {}, replaceChildren() {}, setAttribute() {}, addEventListener() {},
    querySelector() { return null; }, insertBefore() { calls.push("insert"); },
  });
  const page = vm.createContext({
    h: element, empty: element, spinner: element, icon: element, state: {}, prefs: { read() {} },
    matchMedia: () => ({}), document: { addEventListener() {}, removeEventListener() {} },
    IntersectionObserver: class { observe() {} disconnect() {} },
    URLSearchParams, requestAnimationFrame(callback) { frame = callback; },
    api() { calls.push("fetch"); return request; },
  });
  vm.runInContext(source, page);
  page.createReel = () => ({
    el: element(), activate() {}, deactivate() {}, prepare() {}, mount() {}, unmount() {},
  });
  const view = page.feedView({});
  view.show();
  return { view, frame: () => frame(), resolve, calls };
}

test("salir antes del primer fotograma no arranca el feed", () => {
  const { view, frame, calls } = feed();
  view.hide();
  frame();
  assert.deepEqual(calls, []);
  view.show();
  frame();
  assert.deepEqual(calls, ["fetch"]);
});

test("al descartar la vista se ignoran respuestas pendientes", async () => {
  const { view, frame, resolve, calls } = feed();
  frame();
  view.hide();
  view.destroy();
  resolve({ items: [{ id: "1" }], next: null });
  await new Promise(setImmediate);
  assert.deepEqual(calls, ["fetch"]);
});
