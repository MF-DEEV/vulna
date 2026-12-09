import type { Style } from "./images.ts";

export type Category = "Abstract" | "Landscape" | "Pattern";

export interface Product {
  id: string;
  name: string;
  artist: string;
  category: Category;
  price: number;
  currency: "EUR";
  stock: number;
  rating: number;
  size: string;
  paper: string;
  description: string;
  style: Style;
  palette: readonly [string, string, string];
}

export interface Review {
  id: string;
  author: string;
  rating: number;
  body: string;
  date: string;
}

export const products: readonly Product[] = [
  {
    id: "tide-03",
    name: "Tide 03",
    artist: "Mira Okafor",
    category: "Landscape",
    price: 48,
    currency: "EUR",
    stock: 14,
    rating: 4.6,
    size: "50 × 70 cm",
    paper: "Hahnemühle Photo Rag, 308 g",
    description:
      "Three layers of sea at low tide, printed in pigment ink. Part of a series made on the same beach over a year.",
    style: "dunes",
    palette: ["#e9e4d8", "#5b7083", "#1f2a35"],
  },
  {
    id: "halftone-sun",
    name: "Halftone Sun",
    artist: "Jonas Pihl",
    category: "Abstract",
    price: 36,
    currency: "EUR",
    stock: 22,
    rating: 4.8,
    size: "40 × 50 cm",
    paper: "Munken Pure, 240 g",
    description:
      "A sun drawn only with dots. Up close it falls apart into a grid, from across the room it glows.",
    style: "halftone",
    palette: ["#f3efe6", "#e2572c", "#2b2420"],
  },
  {
    id: "orbit",
    name: "Orbit",
    artist: "Ana Ferreira",
    category: "Abstract",
    price: 42,
    currency: "EUR",
    stock: 8,
    rating: 4.3,
    size: "50 × 70 cm",
    paper: "Hahnemühle Photo Rag, 308 g",
    description:
      "Rings around a point that sits just off centre, so the eye keeps trying to fix it.",
    style: "orbit",
    palette: ["#101418", "#d9d4c7", "#8c7a5b"],
  },
  {
    id: "field-grid",
    name: "Field Grid",
    artist: "Lea Brandt",
    category: "Pattern",
    price: 32,
    currency: "EUR",
    stock: 30,
    rating: 4.1,
    size: "30 × 40 cm",
    paper: "Munken Pure, 240 g",
    description:
      "A grid of tiles where every tenth one is filled in. Based on a field of rapeseed seen from a plane.",
    style: "grid",
    palette: ["#f1eee5", "#c9b458", "#3a3a32"],
  },
  {
    id: "dusk-bands",
    name: "Dusk Bands",
    artist: "Mira Okafor",
    category: "Landscape",
    price: 54,
    currency: "EUR",
    stock: 5,
    rating: 4.9,
    size: "60 × 80 cm",
    paper: "Hahnemühle Photo Rag, 308 g",
    description:
      "The last twenty minutes of a summer evening, one band of colour for every two minutes.",
    style: "bands",
    palette: ["#f0c9a0", "#9c5a6b", "#22223a"],
  },
  {
    id: "low-sun",
    name: "Low Sun",
    artist: "Tomás Rey",
    category: "Landscape",
    price: 40,
    currency: "EUR",
    stock: 0,
    rating: 4.7,
    size: "50 × 70 cm",
    paper: "Munken Pure, 240 g",
    description:
      "A winter sun sitting on the horizon. The first edition sold out; a reprint is on the way.",
    style: "sun",
    palette: ["#e8e2d4", "#d3542f", "#2d3b36"],
  },
  {
    id: "blue-dots",
    name: "Blue Dots",
    artist: "Jonas Pihl",
    category: "Pattern",
    price: 28,
    currency: "EUR",
    stock: 40,
    rating: 3.9,
    size: "30 × 40 cm",
    paper: "Munken Pure, 240 g",
    description: "The same dot grid as Halftone Sun, in two blues. Calm and a bit nerdy.",
    style: "halftone",
    palette: ["#eef1f4", "#2f5fd0", "#14213d"],
  },
  {
    id: "night-rings",
    name: "Night Rings",
    artist: "Ana Ferreira",
    category: "Abstract",
    price: 44,
    currency: "EUR",
    stock: 11,
    rating: 4.4,
    size: "50 × 70 cm",
    paper: "Hahnemühle Photo Rag, 308 g",
    description: "The dark sibling of Orbit, printed in deep blue with warm rings.",
    style: "orbit",
    palette: ["#0d1b2a", "#e0b872", "#415a77"],
  },
  {
    id: "dune-study",
    name: "Dune Study",
    artist: "Tomás Rey",
    category: "Landscape",
    price: 38,
    currency: "EUR",
    stock: 17,
    rating: 4.2,
    size: "40 × 50 cm",
    paper: "Munken Pure, 240 g",
    description: "Sand ridges in the late afternoon, reduced to four lines and their shadows.",
    style: "dunes",
    palette: ["#f4e9d8", "#d39b5f", "#5e3b24"],
  },
  {
    id: "tile-rhythm",
    name: "Tile Rhythm",
    artist: "Lea Brandt",
    category: "Pattern",
    price: 34,
    currency: "EUR",
    stock: 19,
    rating: 4.0,
    size: "40 × 50 cm",
    paper: "Munken Pure, 240 g",
    description: "Square tiles in two greens. The rhythm changes every seven rows.",
    style: "grid",
    palette: ["#e7eee8", "#3f7d5b", "#1d3027"],
  },
  {
    id: "first-light",
    name: "First Light",
    artist: "Tomás Rey",
    category: "Landscape",
    price: 46,
    currency: "EUR",
    stock: 9,
    rating: 4.5,
    size: "50 × 70 cm",
    paper: "Hahnemühle Photo Rag, 308 g",
    description: "The same horizon as Low Sun, at six in the morning in June.",
    style: "sun",
    palette: ["#f6efe2", "#f0a63a", "#4a5a6a"],
  },
  {
    id: "signal-bands",
    name: "Signal Bands",
    artist: "Jonas Pihl",
    category: "Abstract",
    price: 30,
    currency: "EUR",
    stock: 25,
    rating: 3.8,
    size: "30 × 40 cm",
    paper: "Munken Pure, 240 g",
    description: "Stripes taken from an old test card, slowed down and printed large.",
    style: "bands",
    palette: ["#ececec", "#3c3c3c", "#b8322a"],
  },
];

const authors = ["Kasia", "Tom", "Priya", "Lukas", "Ines", "Sam", "Noor", "Elif", "Bram"];
const bodies = [
  "Even better in person. The paper has a lovely weight to it.",
  "Arrived well packed, in a tube with card ends.",
  "Colours are a little warmer than on screen, which I prefer.",
  "Hung it above the desk and keep looking at it.",
  "Took a week to arrive, but worth the wait.",
  "Bought a second one as a gift.",
  "The print is sharp right up to the edge.",
];

/** A few reviews per product, the same every time. */
export function reviewsFor(product: Product): Review[] {
  let seed = 7;
  for (let i = 0; i < product.id.length; i++) {
    seed = (seed * 31 + product.id.charCodeAt(i)) >>> 0;
  }
  const next = () => {
    seed = (seed * 1_103_515_245 + 12_345) >>> 0;
    return seed;
  };
  const count = 2 + (next() % 3);
  return Array.from({ length: count }, (_, i) => ({
    id: `${product.id}-r${String(i + 1)}`,
    author: authors[next() % authors.length] ?? "Anon",
    rating: Math.min(5, Math.max(3, Math.round(product.rating) - (next() % 2))),
    body: bodies[next() % bodies.length] ?? "",
    date: new Date(Date.UTC(2026, 10 - i, 1 + (next() % 27))).toISOString().slice(0, 10),
  }));
}
