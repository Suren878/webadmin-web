// Runs before first paint, so the page never flashes the wrong theme: the one chosen on the site,
// else the device's (light or dark), following it while the page is open.
(function () {
	var media = window.matchMedia ? window.matchMedia('(prefers-color-scheme: light)') : null;
	function chosen() {
		try {
			return localStorage.getItem('theme');
		} catch (e) {
			return null;
		}
	}
	function apply(theme) {
		document.documentElement.dataset.theme = theme;
		var meta = document.querySelector('meta[name="theme-color"]');
		if (meta) meta.setAttribute('content', theme === 'light' ? '#f2f2f7' : '#0b0b0c');
	}
	apply(chosen() || (media && media.matches ? 'light' : 'dark'));
	if (media && media.addEventListener)
		media.addEventListener('change', function (e) {
			if (!chosen()) apply(e.matches ? 'light' : 'dark');
		});
})();
