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

  const wasmReady = initWasm();

  function readPackedString(packed) {
    const val = BigInt.asUintN(64, packed);
    const ptr = Number(val >> 32n);
    const len = Number(val & 0xffffffffn);
    const view = new Uint8Array(wasmMemory.buffer, ptr, len);
    return decoder.decode(view);
  }

  function callWithJsonBody(fnName, bodyText) {
    const bytes = encoder.encode(bodyText || "{}");
    const ptr = wasmExports.wasm_alloc(bytes.length);
    if (bytes.length > 0) {
      new Uint8Array(wasmMemory.buffer, ptr, bytes.length).set(bytes);
    }
    let packed;
    try {
      packed = wasmExports[fnName](ptr, bytes.length);
    } finally {
      wasmExports.wasm_free(ptr, bytes.length);
    }
    return readPackedString(packed);
  }

  function jsonResponse(text) {
    return new Response(text, {
      status: 200,
      headers: { "Content-Type": "application/json" },
    });
  }

  window.fetch = async (input, init) => {
    const rawUrl = typeof input === "string" ? input : (input && input.url) || "";
    const urlPath = rawUrl.split("?")[0];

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
      return jsonResponse(readPackedString(wasmExports.wasm_get_state()));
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

    return origFetch(input, init);
  };
})();
