// Home widgets the way models wrote them before the house style existed (the
// owner's screenshot, Dec 2026): their own fonts, greys and buttons, a title
// that repeats the card's in spaced capitals, lists indented by the browser
// default. The fake model saves these with save_widget for widgets.e2e.ts, so
// the test shows what the house style does to widgets nobody regenerates.

const CLOCK = `<!doctype html><html><head><style>
  body { font-family: -apple-system, "Helvetica Neue", sans-serif; color: #1a1a1a; padding: 4px 0; }
  .day { font-size: 12px; letter-spacing: .12em; text-transform: uppercase; color: #777; }
  .time { font-size: 52px; font-weight: 700; line-height: 1; margin: 4px 0 8px; }
  .time small { font-size: 18px; color: #888; font-weight: 400; }
  .date { color: #444; font-size: 14px; padding-bottom: 14px; border-bottom: 1px solid #ccc; }
  .zones { display: grid; grid-template-columns: repeat(3, 1fr); margin-top: 14px; }
  .zones b { display: block; font-size: 16px; }
  .zones span { color: #666; font-size: 13px; }
</style></head><body>
  <div class="day" id="day">Sunday</div>
  <div class="time"><span id="hm">11:36</span> <small id="s">47</small></div>
  <div class="date" id="date">December 13, 2026</div>
  <div class="zones">
    <div><b data-tz="America/New_York">11:36</b><span>New York</span></div>
    <div><b data-tz="Europe/London">04:36</b><span>London</span></div>
    <div><b data-tz="Asia/Shanghai">12:36</b><span>Shanghai</span></div>
  </div>
</body></html>`;

const MARKET = `<!doctype html><html><head><style>
  body { font-family: system-ui, sans-serif; color: light-dark(#111, #eee); }
  h2 { font-size: 13px; letter-spacing: .15em; text-transform: uppercase; color: #666; margin: 8px 0 12px; }
  li { display: flex; justify-content: space-between; padding: 8px 0; border-bottom: 1px solid #ddd; }
  .sym { font-weight: 700; font-size: 15px; }
  .name { color: #777; font-size: 12px; }
  .px { text-align: right; font-weight: 600; }
  .up { color: #16a34a; } .down { color: #dc2626; }
  button { margin-top: 12px; padding: 6px 14px; border-radius: 8px; border: 1px solid #aaa; background: #fff; font-size: 13px; }
</style></head><body>
  <h2>Market Watch</h2>
  <ul id="list"></ul>
  <button onclick="load()">Refresh</button>
  <script>
    var SYMBOLS = ["AAPL", "NVDA", "TSLA", "SPY", "MSFT"];
    async function load() {
      var qs = await window.zwork.quotes(SYMBOLS);
      document.getElementById("list").innerHTML = qs.map(function (q) {
        var cls = q.changePct >= 0 ? "up" : "down";
        return '<li><div><div class="sym">' + q.symbol + '</div><div class="name">' + q.name + '</div></div>' +
          '<div class="px"><div>' + q.price.toFixed(2) + '</div><div class="' + cls + '">' +
          (q.changePct >= 0 ? "+" : "") + q.changePct.toFixed(2) + '%</div></div></li>';
      }).join("");
    }
    load();
  </script>
</body></html>`;

const HABITS = `<!doctype html><html><head><style>
  body { font-family: "Segoe UI", Roboto, sans-serif; }
  h3 { font-size: 13px; letter-spacing: .14em; text-transform: uppercase; color: #666; }
  .bar { height: 6px; background: #d6d3cc; border-radius: 3px; margin: 10px 0 16px; }
  .bar div { height: 100%; width: 0; background: #4caf50; border-radius: 3px; }
  ul li { list-style: none; padding: 6px 0; font-size: 16px; }
  input { width: 18px; height: 18px; margin-right: 10px; vertical-align: middle; }
  .foot { color: #888; font-size: 12px; margin-top: 16px; }
</style></head><body>
  <h3>Daily Habits</h3>
  <div class="bar"><div id="fill"></div></div>
  <ul id="list"></ul>
  <div class="foot" id="foot">0 of 4 done today · resets each morning</div>
  <script>
    var HABITS = ["Exercise", "Read 30 min", "Drink water", "No late screens"];
    var done = (window.zwork.state && window.zwork.state.done) || [];
    function draw() {
      document.getElementById("list").innerHTML = HABITS.map(function (h, i) {
        return '<li><label><input type="checkbox" data-i="' + i + '"' + (done.indexOf(i) >= 0 ? " checked" : "") + '>' + h + '</label></li>';
      }).join("");
      document.getElementById("fill").style.width = (done.length / HABITS.length) * 100 + "%";
      document.getElementById("foot").textContent = done.length + " of 4 done today · resets each morning";
    }
    document.addEventListener("change", function (e) {
      var i = Number(e.target.dataset.i);
      done = e.target.checked ? done.concat(i) : done.filter(function (d) { return d !== i; });
      window.zwork.save({ done: done });
      draw();
    });
    draw();
  </script>
</body></html>`;

export const E2E_WIDGETS = [
  { title: "Clock & World Times", html: CLOCK },
  { title: "Market Watch", html: MARKET },
  { title: "Daily Habits", html: HABITS },
];

// A widget written as a spec (OpenUI Lang, zWork's widget library), saved when
// the user presses "Add to Home" under a reply. Home draws it with its own
// components. The long title and item check that text wraps instead of spilling.
export const E2E_SPEC_WIDGET = {
  title: "Reading list for the quarterly planning offsite with the whole regional team",
  ui: `root = Stack([kpis, chart, books, ask])
kpis = Stack([Metric("Pages read", "1,240", "+8%"), Metric("Books left", "3", "-1")], "row")
chart = BarChart(["Oct", "Nov", "Dec"], [Series("Pages", [380, 420, 440]), Series("Goal", [400, 400, 400])])
books = List([Item("Thinking in Systems", "Donella Meadows", "Done"), Item("An unusually long book title that keeps going well past the edge of a small card", "Somebody with a long name too", "Next")])
ask = Buttons([Button("Suggest the next book", @ToAssistant("Suggest the next book for my reading list"))])`,
};
