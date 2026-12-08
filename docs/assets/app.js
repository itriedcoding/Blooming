/* Blooming docs: nav, search, copy buttons, heading anchors. No dependencies. */
(function () {
  'use strict';

  var body = document.body;
  var page = body.getAttribute('data-page');

  // Active navigation entry.
  var links = document.querySelectorAll('.sidebar a[data-nav]');
  links.forEach(function (link) {
    if (link.getAttribute('data-nav') === page) {
      link.classList.add('is-active');
      link.setAttribute('aria-current', 'page');
    }
  });

  // Mobile navigation.
  var toggle = document.querySelector('.menu-toggle');
  var overlay = document.querySelector('.sidebar-overlay');
  function closeNav() { body.classList.remove('nav-open'); if (toggle) { toggle.setAttribute('aria-expanded', 'false'); } }
  if (toggle) {
    toggle.addEventListener('click', function () {
      var open = body.classList.toggle('nav-open');
      toggle.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
  }
  if (overlay) { overlay.addEventListener('click', closeNav); }
  document.addEventListener('keydown', function (event) {
    if (event.key === 'Escape') { closeNav(); }
  });

  // Sidebar search. Both the header and mobile inputs drive the same filter.
  var searches = document.querySelectorAll('[data-docs-search]');
  var empty = document.querySelector('.sidebar-empty');
  searches.forEach(function (search) {
    search.addEventListener('input', function () {
      var term = search.value.trim().toLowerCase();
      var visible = 0;
      var groups = {};
      links.forEach(function (link) {
        var text = (link.textContent || '').toLowerCase();
        var match = term === '' || text.indexOf(term) !== -1;
        link.style.display = match ? '' : 'none';
        if (match) { visible++; }
        var group = link.closest('.sidebar-group');
        if (group) {
          var key = group.getAttribute('data-group');
          groups[key] = groups[key] || false;
          if (match) { groups[key] = true; }
        }
      });
      Object.keys(groups).forEach(function (key) {
        var group = document.querySelector('.sidebar-group[data-group="' + key + '"]');
        if (group) { group.style.display = groups[key] ? '' : 'none'; }
      });
      if (empty) { empty.classList.toggle('is-visible', visible === 0); }
      searches.forEach(function (other) {
        if (other !== search && other.value !== search.value) { other.value = search.value; }
      });
    });
  });

  // Copy buttons for every code block.
  document.querySelectorAll('.code').forEach(function (block) {
    var button = document.createElement('button');
    button.type = 'button';
    button.className = 'copy';
    button.textContent = 'copy';
    button.setAttribute('aria-label', 'Copy code');
    button.addEventListener('click', function () {
      var code = block.querySelector('code');
      if (!code) { return; }
      var text = code.innerText;
      var done = function () {
        button.textContent = 'copied';
        button.classList.add('copied');
        window.setTimeout(function () {
          button.textContent = 'copy';
          button.classList.remove('copied');
        }, 1600);
      };
      if (navigator.clipboard && window.isSecureContext) {
        navigator.clipboard.writeText(text).then(done, function () { fallback(text, done); });
      } else {
        fallback(text, done);
      }
    });
    block.appendChild(button);
  });

  function fallback(text, done) {
    var area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    try { document.execCommand('copy'); done(); } catch (error) { /* clipboard unavailable */ }
    document.body.removeChild(area);
  }

  // Anchor links on h2/h3.
  document.querySelectorAll('.content h2[id], .content h3[id]').forEach(function (heading) {
    var anchor = document.createElement('a');
    anchor.className = 'anchor';
    anchor.href = '#' + heading.id;
    anchor.textContent = '#';
    anchor.setAttribute('aria-label', 'Link to ' + heading.textContent);
    heading.appendChild(anchor);
  });

  // Highlight the section currently in view in the table of contents.
  var tocLinks = document.querySelectorAll('.toc a[href^="#"]');
  if (tocLinks.length && 'IntersectionObserver' in window) {
    var targets = [];
    tocLinks.forEach(function (link) {
      var target = document.getElementById(link.getAttribute('href').slice(1));
      if (target) { targets.push({ link: link, target: target }); }
    });
    var observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (!entry.isIntersecting) { return; }
        targets.forEach(function (item) {
          item.link.style.color = item.target === entry.target ? 'var(--fg)' : '';
        });
      });
    }, { rootMargin: '-80px 0px -70% 0px' });
    targets.forEach(function (item) { observer.observe(item.target); });
  }
})();
