import { describe, expect, it } from "vitest";
import { highlightParts, matches, search, slug, type SearchEntry } from "./settingsSearch";

const entries: SearchEntry[] = [
  { id: "s-audio", kind: "section", section: "audio", label: "Audio", hint: "", keywords: "sound" },
  { id: "r-audio-microphone", kind: "row", section: "audio", label: "Microphone", hint: "", keywords: "mic input" },
  { id: "r-audio-laugh", kind: "row", section: "audio", label: "Laugh markers", hint: "Marks moments when the mic gets louder", keywords: "" },
  { id: "s-capture", kind: "section", section: "capture", label: "Capture", hint: "", keywords: "" },
  { id: "r-capture-encoder", kind: "row", section: "capture", label: "Encoder", hint: "", keywords: "nvenc gpu" },
];

describe("matches", () => {
  it("needs every word, in any field, ignoring case and accents", () => {
    expect(matches("MIC aud", "Audio", "Microphone")).toBe(true);
    expect(matches("mic video", "Audio", "Microphone")).toBe(false);
    expect(matches("resume", "Résumé")).toBe(true);
    expect(matches("   ", "anything")).toBe(true);
  });
  it("matches word starts only", () => {
    expect(matches("mic", "high dynamic range")).toBe(false);
    expect(matches("kill", "multi-kill")).toBe(true);
  });
});

describe("search", () => {
  it("finds rows through their section title and keywords", () => {
    const { inOrder } = search(entries, "audio mic");
    expect(inOrder.map((h) => h.id)).toEqual(["r-audio-microphone", "r-audio-laugh"]);
    expect(search(entries, "nvenc").inOrder.map((h) => h.id)).toEqual(["r-capture-encoder"]);
  });
  it("ranks label starts first, page order breaks ties", () => {
    const { ranked } = search(entries, "mic");
    expect(ranked[0].id).toBe("r-audio-microphone");
    expect(ranked[0].sectionTitle).toBe("Audio");
  });
  it("returns nothing for an empty query", () => {
    expect(search(entries, "").ranked).toEqual([]);
  });
});

describe("highlightParts", () => {
  it("marks every occurrence of every word", () => {
    expect(highlightParts("Laugh threshold", "la th")).toEqual([
      { text: "La", hit: true },
      { text: "ugh ", hit: false },
      { text: "th", hit: true },
      { text: "reshold", hit: false },
    ]);
  });
});

it("slug", () => {
  expect(slug("Discord on its own track")).toBe("discord-on-its-own-track");
});
