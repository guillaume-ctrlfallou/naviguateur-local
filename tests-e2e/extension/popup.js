chrome.tabs.query({ active: true, currentWindow: true }).then(([onglet]) => (document.title = onglet.url));
