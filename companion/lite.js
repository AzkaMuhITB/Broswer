// Mode Lite: situs tetap tampil dari server aslinya, tetapi iklan, pelacak,
// video otomatis, dan animasi tidak berjalan. Tidak ada perantara, jadi isi
// halaman tidak pernah lewat pihak lain.

const BLOCKED = [
  // Iklan
  "2mdn.net", "3lift.com", "33across.com", "adcolony.com", "adform.net", "adnxs.com", "adroll.com", "adsafeprotected.com",
  "adsrvr.org", "adthrive.com", "amazon-adsystem.com", "bidswitch.net", "casalemedia.com", "contextweb.com", "criteo.com",
  "criteo.net", "doubleclick.net", "doubleverify.com", "exponential.com", "gumgum.com", "googleadservices.com",
  "googlesyndication.com", "indexww.com", "innovid.com", "media.net", "mgid.com", "moatads.com", "openx.net",
  "outbrain.com", "popads.net", "propellerads.com", "pubmatic.com", "revcontent.com", "rubiconproject.com",
  "serving-sys.com", "sharethrough.com", "smartadserver.com", "sonobi.com", "sovrn.com", "taboola.com", "teads.tv",
  "yieldmo.com", "zedo.com",
  // Pelacak
  "agkn.com", "amplitude.com", "bluekai.com", "chartbeat.com", "chartbeat.net", "clarity.ms", "comscore.com",
  "crazyegg.com", "crwdcntrl.net", "demdex.net", "everesttech.net", "exelator.com", "fullstory.com",
  "google-analytics.com", "hotjar.com", "krxd.net", "mathtag.com", "mixpanel.com", "mouseflow.com", "newrelic.com",
  "nr-data.net", "omtrdc.net", "parsely.com", "quantserve.com", "rlcdn.com", "scorecardresearch.com", "tapad.com",
  "onesignal.com", "pushengage.com",
];
const RESOURCES = ["sub_frame", "stylesheet", "script", "image", "font", "object", "xmlhttprequest", "ping", "media", "websocket", "other"];

function rules(offSites) {
  const except = offSites.length ? { excludedInitiatorDomains: offSites } : {};
  return [
    { id: 1, action: { type: "block" }, condition: { requestDomains: BLOCKED, resourceTypes: RESOURCES, domainType: "thirdParty", ...except } },
    { id: 2, action: { type: "block" }, condition: { resourceTypes: ["ping", "csp_report"], ...except } },
    // Situs dan CDN yang mendukungnya mengirim gambar yang lebih kecil.
    {
      id: 3,
      action: { type: "modifyHeaders", requestHeaders: [{ header: "Save-Data", operation: "set", value: "on" }] },
      condition: {
        resourceTypes: ["main_frame", ...RESOURCES],
        ...except,
        ...(offSites.length && { excludedRequestDomains: offSites }),
      },
    },
  ];
}

export async function applyLite({ lite, lite_off_sites }) {
  const old = await chrome.declarativeNetRequest.getSessionRules();
  await chrome.declarativeNetRequest.updateSessionRules({
    removeRuleIds: old.map((r) => r.id),
    addRules: lite ? rules(lite_off_sites) : [],
  });
}

/** Skrip pembatas kualitas video YouTube, tidak bergantung pada mode Lite. */
export const videoScripts = ({ video_height }) =>
  [480, 720].includes(video_height)
    ? [{
        id: "youtube",
        js: [`video-${video_height}.js`, "youtube.js"],
        matches: ["https://www.youtube.com/*", "https://www.youtube-nocookie.com/*"],
        allFrames: true,
        runAt: "document_start",
        world: "MAIN",
        persistAcrossSessions: false,
      }]
    : [];

/** Skrip isi untuk `chrome.scripting.registerContentScripts`. */
export const liteScripts = ({ lite, lite_off_sites }) =>
  lite
    ? [{
        id: "lite",
        js: ["lite-page.js"],
        css: ["lite-page.css"],
        matches: ["http://*/*", "https://*/*"],
        ...(lite_off_sites.length && { excludeMatches: lite_off_sites.map((s) => `*://*.${s}/*`) }),
        allFrames: true,
        runAt: "document_start",
        persistAcrossSessions: false,
      }]
    : [];
