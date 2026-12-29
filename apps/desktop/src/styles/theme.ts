import { createTheme } from "@openuidev/react-ui"

// Single source of truth binding OpenUI's interactive accent tokens (primary buttons,
// switches, focus rings, brand text) to Traday's unified bronze accent (--accent).
export const tradayLightTheme = createTheme({
  interactiveAccentDefault: "#8c6226",
  interactiveAccentHover: "#78531f",
  interactiveAccentPressed: "#664619",
  interactiveAccentDisabled: "rgba(140, 98, 38, 0.40)",
  textAccentPrimary: "#ffffff",
  textAccentSecondary: "rgba(255, 255, 255, 0.78)",
  textAccentTertiary: "rgba(255, 255, 255, 0.42)",
  textBrand: "#8c6226",
  borderAccent: "rgba(140, 98, 38, 0.20)",
  borderAccentEmphasis: "rgba(140, 98, 38, 0.45)",
})

export const tradayDarkTheme = createTheme({
  interactiveAccentDefault: "#d9ad68",
  interactiveAccentHover: "#e2bc7f",
  interactiveAccentPressed: "#c99b54",
  interactiveAccentDisabled: "rgba(217, 173, 104, 0.38)",
  textAccentPrimary: "#1a140a",
  textAccentSecondary: "rgba(26, 20, 10, 0.72)",
  textAccentTertiary: "rgba(26, 20, 10, 0.42)",
  textBrand: "#d9ad68",
  borderAccent: "rgba(217, 173, 104, 0.26)",
  borderAccentEmphasis: "rgba(217, 173, 104, 0.48)",
})
