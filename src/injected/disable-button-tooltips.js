(() => {
  const controls = 'button, [role="button"], [role="tab"], input[type="button"], input[type="submit"], input[type="reset"]';
  const titledControls = `:is(${controls})[title], :is(${controls}) [title]`;

  function removeTitle(element) {
    const title = element.getAttribute('title');
    if (element.matches(controls) && title && !element.hasAttribute('aria-label') && !element.hasAttribute('aria-labelledby') && !element.textContent.trim()) {
      element.setAttribute('aria-label', title);
    }
    element.removeAttribute('title');
  }

  function scan(element) {
    if (element.nodeType !== Node.ELEMENT_NODE) return;
    if (element.matches(titledControls)) removeTitle(element);
    element.querySelectorAll(titledControls).forEach(removeTitle);
  }

  new MutationObserver(changes => {
    for (const change of changes) {
      if (change.type === 'attributes' && change.target.matches(titledControls)) removeTitle(change.target);
      for (const node of change.addedNodes) scan(node);
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['title', 'role'] });

  scan(document.documentElement);
})();
