# 12A

The opening and closing passes are original animated artwork. In between them is the actual EARAI app running against a disposable Python project with a local Qwen4 35B model. Cuts compress waiting time. The cursor is animated for legibility. The five checks cover the requested free seat, two fallback choices, preserving a different valid preference and a full flight. This tiny example is a seat selection function. It does not implement concurrent seat reservations or a booking backend.

## Replay

Run from the repository root. Install Python with NumPy, SciPy and Playwright with Chromium, plus FFmpeg and npm.

```sh
mkdir -p promo/flight/assets/fonts
cp ui/EARAI.png promo/flight/assets/
cp ui/latin.woff2 ui/mono-latin.woff2 promo/flight/assets/fonts/
npm install --prefix target/film --ignore-scripts --no-audit --no-fund gsap@3.13.0
cp target/film/node_modules/gsap/dist/gsap.min.js promo/flight/assets/
python3 promo/flight/score.py
python3 promo/flight/render.py --check
python3 promo/flight/render.py
```

Open `index.html` locally and click to replay. The render uses the included screenshots. To record a different run, build the macOS application, ensure Docker has `python:3.12-slim` and run `python3 promo/flight/capture.py` with the Qwen4 driver available. This writes new captures and uses the local model. Results and timing will vary. Inspect the new framing before publishing.
