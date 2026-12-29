# The children who lived

A documentary built on real figures: the under-five mortality rate, World Bank indicator SH.DYN.MORT, estimated by the UN Inter-agency Group for Child Mortality Estimation. The CSV files in `data/` hold the values as downloaded on 28 December 2026. World Bank data is published under CC BY 4.0.

Every number spoken or shown comes from those files. The world rate was 93.5 deaths per 1,000 live births in 1990 and 37.4 in 2024, a fall of 60%. The first scene rounds those to 9 and 4 in 100.

It uses `line-story`, `bar-race`, `map-journey` and `icon-count`.

```sh
video render examples/05-child-survival
video check examples/05-child-survival
```

The claim about Africa refers to countries whose 2024 rate is above 93.5; they can be listed from `data/map-2024.csv`.
