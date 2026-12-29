(() => {
  "use strict";

  window.ASSET_MANIFEST_URL = "./forge/manifest.json";

  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const origFetch = window.fetch.bind(window);

  let wasmExports = null;
  let wasmMemory = null;

  async function initWasm() {
    const imports = {};
    let instance;
    if (WebAssembly.instantiateStreaming) {
      try {
        const res = await origFetch("./rpg_wasm.wasm");
        if (!res.ok) throw new Error(`Failed to fetch rpg_wasm.wasm: ${res.status}`);
        ({ instance } = await WebAssembly.instantiateStreaming(res, imports));
      } catch (_err) {
        const res = await origFetch("./rpg_wasm.wasm");
        if (!res.ok) throw new Error(`Failed to fetch rpg_wasm.wasm: ${res.status}`);
        const bytes = await res.arrayBuffer();
        ({ instance } = await WebAssembly.instantiate(bytes, imports));
      }
    } else {
      const res = await origFetch("./rpg_wasm.wasm");
      if (!res.ok) throw new Error(`Failed to fetch rpg_wasm.wasm: ${res.status}`);
      const bytes = await res.arrayBuffer();
      ({ instance } = await WebAssembly.instantiate(bytes, imports));
    }
    wasmExports = instance.exports;
    wasmMemory = wasmExports.memory;
  }

  let wasmInitError = null;
  const wasmReady = initWasm().catch((err) => {
    wasmInitError = err;
  });

  function ensureWasmReady() {
    if (wasmInitError) {
      throw wasmInitError;
    }
    if (!wasmExports || !wasmMemory) {
      throw new Error("WASM runtime failed to initialize");
    }
  }

  function readPackedString(packed) {
    const val = BigInt.asUintN(64, packed);
    const ptr = Number(val >> 32n);
    const len = Number(val & 0xffffffffn);
    const view = new Uint8Array(wasmMemory.buffer, ptr, len);
    return decoder.decode(view);
  }

  function callWithJsonBody(fnName, bodyText) {
    ensureWasmReady();
    const bytes = encoder.encode(bodyText || "{}");
    const ptr = bytes.length > 0 ? wasmExports.wasm_alloc(bytes.length) : 0;
    if (bytes.length > 0) {
      if (ptr === 0) {
        throw new Error("WASM allocation failed");
      }
      new Uint8Array(wasmMemory.buffer, ptr, bytes.length).set(bytes);
    }
    let packed;
    try {
      packed = wasmExports[fnName](ptr, bytes.length);
    } finally {
      if (ptr !== 0 && bytes.length > 0) {
        wasmExports.wasm_free(ptr, bytes.length);
      }
    }
    return readPackedString(packed);
  }

  function jsonResponse(text) {
    let status = 200;
    try {
      const parsed = JSON.parse(text);
      if (parsed && typeof parsed === "object" && typeof parsed.error === "string") {
        status = 400;
      }
    } catch (_) {}
    return new Response(text, {
      status,
      headers: { "Content-Type": "application/json" },
    });
  }

  window.fetch = async (input, init) => {
    const rawUrl = typeof input === "string" ? input : (input && input.url) || "";
    let urlPath = rawUrl.split("?")[0];
    try {
      urlPath = new URL(rawUrl, window.location.href).pathname;
    } catch (_) {}

    if (urlPath === "/api/models") {
      return origFetch("./api/models.json", init);
    }
    if (urlPath === "/api/item_models") {
      return origFetch("./api/item_models.json", init);
    }
    if (urlPath === "/api/tile_models") {
      return origFetch("./api/tile_models.json", init);
    }
    if (urlPath === "/api/state") {
      await wasmReady;
      ensureWasmReady();
      return jsonResponse(readPackedString(wasmExports.wasm_get_state()));
    }
    if (urlPath === "/api/preview") {
      await wasmReady;
      const body = init && typeof init.body === "string" ? init.body : "{}";
      return jsonResponse(callWithJsonBody("wasm_preview_action", body));
    }
    if (urlPath === "/api/preview_character") {
      await wasmReady;
      const body = init && typeof init.body === "string" ? init.body : "{}";
      return jsonResponse(callWithJsonBody("wasm_preview_character", body));
    }
    if (urlPath === "/api/action") {
      await wasmReady;
      const body = init && typeof init.body === "string" ? init.body : "{}";
      return jsonResponse(callWithJsonBody("wasm_step_action", body));
    }
    if (urlPath === "/api/reset") {
      await wasmReady;
      const body = init && typeof init.body === "string" ? init.body : "{}";
      return jsonResponse(callWithJsonBody("wasm_reset", body));
    }
    if (urlPath === "/api/bug_pin") {
      let note = "";
      try {
        const parsed = JSON.parse((init && init.body) || "{}");
        note = parsed.note || "";
      } catch (_) {}
      window.__wasmBugPins = window.__wasmBugPins || [];
      const seq = window.__wasmBugPins.length + 1;
      window.__wasmBugPins.push({ seq, note, timestamp: Date.now() });
      return jsonResponse(JSON.stringify({
        ok: true,
        session_id: "wasm_session",
        seq,
        world_tick: 0,
        area: "",
        screenshot_file: null,
      }));
    }

    return origFetch(input, init);
  };
})();
