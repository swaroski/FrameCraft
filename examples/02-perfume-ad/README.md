# Nor

A 20 second product film for an invented perfume. The bottle is built from six solids in the project file, so its proportions, colours and engraving can be changed without a modelling program.

It uses `product-hero`, `macro-shot`, `studio-light` and `rack-focus`.

```sh
video render examples/02-perfume-ad
video render examples/02-perfume-ad --variant square
```

To show another product, change the `bottle` group in each scene and the two text layers. The moving `area` light in the first scene makes the highlight travel along the edge.
