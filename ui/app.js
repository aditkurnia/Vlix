const { invoke } = window.__TAURI__.core;
const { open: openDialog } = window.__TAURI__.dialog;
const { listen } = window.__TAURI__.event;

let mediaServerPort = 0;
let libraryData = { items: [], settings: {} };
let selectedCategory = "movie";
let selectedMetadata = null;
let currentDetailItem = null;
let activePlayback = null;
let progressSaveTimer = null;
let searchDebounceTimer = null;
let pendingUpdateInfo = null;

// --- Helpers ---
function imgUrl(localPath, remoteUrl) {
  if (localPath && mediaServerPort) {
    return `http://127.0.0.1:${mediaServerPort}/image?path=${encodeURIComponent(localPath)}`;
  }
  return remoteUrl || "";
}

function formatTime(sec) {
  if (!sec || sec <= 0) return "0:00";
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}

function openModal(id) {
  document.getElementById(id).classList.remove("hidden");
}

function closeModal(id) {
  document.getElementById(id).classList.add("hidden");
}

// --- Initialization ---
async function init() {
  mediaServerPort = await invoke("get_media_server_port");
  await refreshLibrary();
  setupEventListeners();
  checkUpdatesSilently();
}

async function refreshLibrary() {
  libraryData = await invoke("get_library");
  renderHero();
  renderCarousels();
  populateSettingsForm();
}

// --- Hero & Carousels ---
function renderHero() {
  const items = libraryData.items || [];
  const heroBackdrop = document.getElementById("hero-backdrop");
  const heroTitle = document.getElementById("hero-title");
  const heroMeta = document.getElementById("hero-meta");
  const heroSynopsis = document.getElementById("hero-synopsis");
  const heroBadge = document.getElementById("hero-badge");
  const playBtn = document.getElementById("hero-play-btn");
  const detailBtn = document.getElementById("hero-detail-btn");

  if (items.length === 0) {
    heroBackdrop.style.backgroundImage = "none";
    heroBadge.textContent = "OFFLINE CINEMA";
    heroTitle.textContent = "Selamat Datang di KatsuoFlix";
    heroMeta.textContent = "Belum ada video di library lokal.";
    heroSynopsis.textContent = "Tekan '+ Tambah Video' untuk menautkan file .mp4/.mkv lokal Anda dengan metadata otomatis.";
    playBtn.classList.add("hidden");
    detailBtn.classList.add("hidden");
    return;
  }

  const featured = items[0];
  const bg = imgUrl(featured.backdrop_local || featured.poster_local, featured.backdrop_url || featured.poster_url);
  heroBackdrop.style.backgroundImage = bg ? `url('${bg}')` : "none";
  heroBadge.textContent = featured.category.toUpperCase();
  heroTitle.textContent = featured.title;
  heroMeta.textContent = [
    featured.year,
    featured.rating ? `★ ${featured.rating.toFixed(1)}` : null,
    featured.studio,
  ].filter(Boolean).join(" • ");
  heroSynopsis.textContent = featured.synopsis;

  playBtn.classList.remove("hidden");
  detailBtn.classList.remove("hidden");
  playBtn.onclick = () => {
    if (featured.episodes && featured.episodes.length > 0) {
      playEpisode(featured, featured.episodes[0]);
    }
  };
  detailBtn.onclick = () => showDetail(featured.id);
}

function renderCarousels() {
  const container = document.getElementById("carousels-container");
  container.innerHTML = "";
  const items = libraryData.items || [];

  const continueWatching = items.filter((item) =>
    (item.episodes || []).some((ep) => ep.progress_seconds > 5 && !ep.completed)
  );
  const movies = items.filter((i) => i.category === "movie");
  const series = items.filter((i) => i.category === "series");
  const anime = items.filter((i) => i.category === "anime");

  const sections = [
    { title: "Lanjut Menonton", list: continueWatching, showProgress: true },
    { title: "Baru Ditambahkan", list: items, showProgress: false },
    { title: "Film", list: movies, showProgress: false },
    { title: "Serial TV", list: series, showProgress: false },
    { title: "Anime", list: anime, showProgress: false },
  ];

  for (const sec of sections) {
    if (sec.list.length === 0) continue;
    const sectionEl = document.createElement("div");
    sectionEl.innerHTML = `<h3 class="carousel-title">${sec.title}</h3>`;
    const row = document.createElement("div");
    row.className = "carousel-row";

    for (const item of sec.list) {
      const card = document.createElement("div");
      card.className = "media-card";
      const poster = imgUrl(item.poster_local, item.poster_url);

      let progressHtml = "";
      if (sec.showProgress && item.episodes.length > 0) {
        const ep = item.episodes.find((e) => e.progress_seconds > 5 && !e.completed) || item.episodes[0];
        const pct = ep.duration_seconds > 0 ? Math.min(100, (ep.progress_seconds / ep.duration_seconds) * 100) : 15;
        progressHtml = `<div class="card-progress-track"><div class="card-progress-fill" style="width:${pct}%"></div></div>`;
      }

      card.innerHTML = `
        <img class="media-card-img" src="${poster}" alt="${item.title}" loading="lazy" />
        ${progressHtml}
        <div class="media-card-title">${item.title}</div>
      `;
      card.onclick = () => showDetail(item.id);
      row.appendChild(card);
    }

    sectionEl.appendChild(row);
    container.appendChild(sectionEl);
  }
}

// --- Detail Modal ---
function showDetail(mediaId) {
  const item = libraryData.items.find((i) => i.id === mediaId);
  if (!item) return;
  currentDetailItem = item;

  document.getElementById("detail-backdrop").src = imgUrl(item.backdrop_local || item.poster_local, item.backdrop_url || item.poster_url);
  document.getElementById("detail-poster").src = imgUrl(item.poster_local, item.poster_url);
  document.getElementById("detail-category-badge").textContent = item.category.toUpperCase();
  document.getElementById("detail-title").textContent = item.title;
  document.getElementById("detail-submeta").textContent = [
    item.year,
    item.rating ? `★ ${item.rating.toFixed(1)}` : null,
    item.studio,
    item.total_episodes ? `${item.total_episodes} Eps` : null,
  ].filter(Boolean).join(" • ");
  document.getElementById("detail-synopsis").textContent = item.synopsis;

  const genresEl = document.getElementById("detail-genres");
  genresEl.innerHTML = (item.genres || []).map((g) => `<span class="genre-chip">${g}</span>`).join("");

  const epList = document.getElementById("detail-episodes");
  epList.innerHTML = "";
  for (const ep of item.episodes || []) {
    const row = document.createElement("div");
    row.className = "episode-item";
    const resumeText = ep.progress_seconds > 5 && !ep.completed
      ? `Lanjut (${formatTime(ep.progress_seconds)})`
      : ep.completed ? "Selesai • Putar Ulang" : "Putar";

    row.innerHTML = `
      <div class="episode-meta">
        <strong>S${ep.season_number} E${ep.episode_number} — ${ep.title}</strong>
        <span class="muted">${ep.subtitle_path ? "Subtitel tersedia" : "Tanpa subtitel"}</span>
      </div>
      <button class="btn-red-sm">${resumeText}</button>
    `;
    row.querySelector("button").onclick = () => playEpisode(item, ep);
    epList.appendChild(row);
  }

  document.getElementById("detail-add-ep-btn").onclick = () => {
    closeModal("detail-modal");
    prefillAddModalFromItem(item);
    openModal("add-modal");
  };

  document.getElementById("detail-delete-btn").onclick = async () => {
    await invoke("delete_media", { mediaId: item.id });
    closeModal("detail-modal");
    await refreshLibrary();
  };

  openModal("detail-modal");
}

function prefillAddModalFromItem(item) {
  selectedCategory = item.category;
  document.querySelectorAll(".cat-tab").forEach((b) => {
    b.classList.toggle("active", b.dataset.cat === selectedCategory);
  });
  selectedMetadata = {
    external_id: item.external_id,
    source: "local",
    category: item.category,
    title: item.title,
    original_title: item.original_title,
    year: item.year,
    rating: item.rating,
    synopsis: item.synopsis,
    genres: item.genres,
    studio: item.studio,
    total_episodes: item.total_episodes,
    poster_url: item.poster_url,
    backdrop_url: item.backdrop_url,
  };
  const preview = document.getElementById("selected-meta-preview");
  preview.textContent = `Menambah episode untuk: ${item.title}`;
  preview.classList.remove("hidden");
  document.getElementById("episode-input").value = (item.episodes?.length || 0) + 1;
}

// --- Video Player & Resume Playback ---
function playEpisode(mediaItem, episode) {
  closeModal("detail-modal");
  activePlayback = { mediaId: mediaItem.id, episode };

  const video = document.getElementById("video-player");
  video.innerHTML = "";

  const srcUrl = `http://127.0.0.1:${mediaServerPort}/video?path=${encodeURIComponent(episode.video_path)}`;
  video.src = srcUrl;

  if (episode.subtitle_path) {
    const track = document.createElement("track");
    track.kind = "subtitles";
    track.label = "Subtitle";
    track.srclang = "id";
    track.default = true;
    track.src = `http://127.0.0.1:${mediaServerPort}/subtitle?path=${encodeURIComponent(episode.subtitle_path)}`;
    video.appendChild(track);
  }

  document.getElementById("player-title").textContent = mediaItem.title;
  document.getElementById("player-subtitle").textContent = `S${episode.season_number} E${episode.episode_number} — ${episode.title}`;
  openModal("player-overlay");

  video.onloadedmetadata = () => {
    if (episode.progress_seconds > 5 && !episode.completed && episode.progress_seconds < video.duration) {
      video.currentTime = episode.progress_seconds;
    }
    video.play().catch(() => {});
  };

  clearInterval(progressSaveTimer);
  progressSaveTimer = setInterval(saveCurrentProgress, 5000);
}

async function saveCurrentProgress() {
  if (!activePlayback) return;
  const video = document.getElementById("video-player");
  if (!video || isNaN(video.duration) || video.duration <= 0) return;

  await invoke("update_playback_progress", {
    mediaId: activePlayback.mediaId,
    episodeId: activePlayback.episode.id,
    progressSeconds: video.currentTime,
    durationSeconds: video.duration,
  }).catch(() => {});
}

async function closePlayer() {
  clearInterval(progressSaveTimer);
  await saveCurrentProgress();
  const video = document.getElementById("video-player");
  video.pause();
  video.removeAttribute("src");
  video.load();
  activePlayback = null;
  closeModal("player-overlay");
  await refreshLibrary();
}

// --- Add Media & Debounce Metadata Search ---
function setupEventListeners() {
  document.querySelectorAll("[data-close]").forEach((btn) => {
    btn.onclick = () => closeModal(btn.dataset.close);
  });

  document.getElementById("btn-open-add").onclick = () => openAddFresh();
  document.getElementById("hero-add-btn").onclick = () => openAddFresh();
  document.getElementById("btn-open-settings").onclick = () => openModal("settings-modal");
  document.getElementById("btn-close-player").onclick = closePlayer;

  document.querySelectorAll(".cat-tab").forEach((tab) => {
    tab.onclick = () => {
      selectedCategory = tab.dataset.cat;
      document.querySelectorAll(".cat-tab").forEach((b) => b.classList.remove("active"));
      tab.classList.add("active");
      triggerDebounceSearch();
    };
  });

  document.getElementById("meta-search-input").addEventListener("input", triggerDebounceSearch);

  document.getElementById("btn-pick-video").onclick = async () => {
    const file = await openDialog({
      multiple: false,
      filters: [{ name: "Video", extensions: ["mp4", "mkv", "webm", "mov", "avi"] }],
    });
    if (file) document.getElementById("video-path-input").value = file;
  };

  document.getElementById("btn-pick-sub").onclick = async () => {
    const file = await openDialog({
      multiple: false,
      filters: [{ name: "Subtitle", extensions: ["srt", "vtt"] }],
    });
    if (file) document.getElementById("sub-path-input").value = file;
  };

  document.getElementById("btn-save-media").onclick = handleSaveMedia;
  document.getElementById("btn-save-settings").onclick = handleSaveSettings;
  document.getElementById("btn-check-update").onclick = () => checkUpdatesManually();
  document.getElementById("btn-start-update").onclick = () => startApkUpdate();

  listen("update-download-progress", (event) => {
    const { percent, downloaded_bytes, total_bytes } = event.payload;
    document.getElementById("update-progress-wrap").classList.remove("hidden");
    document.getElementById("update-progress-bar").style.width = `${percent.toFixed(1)}%`;
    document.getElementById("updater-status-text").textContent =
      `Mengunduh APK: ${percent.toFixed(1)}% (${(downloaded_bytes / 1048576).toFixed(1)} MB / ${(total_bytes / 1048576).toFixed(1)} MB)`;
  });
}

function openAddFresh() {
  selectedMetadata = null;
  document.getElementById("meta-search-input").value = "";
  document.getElementById("search-results").innerHTML = "";
  document.getElementById("search-status").textContent = "";
  document.getElementById("selected-meta-preview").classList.add("hidden");
  document.getElementById("video-path-input").value = "";
  document.getElementById("sub-path-input").value = "";
  openModal("add-modal");
}

function triggerDebounceSearch() {
  clearTimeout(searchDebounceTimer);
  const query = document.getElementById("meta-search-input").value.trim();
  const statusEl = document.getElementById("search-status");
  const resultsEl = document.getElementById("search-results");

  if (!query) {
    statusEl.textContent = "";
    resultsEl.innerHTML = "";
    return;
  }

  statusEl.textContent = "Mencari metadata...";
  searchDebounceTimer = setTimeout(async () => {
    try {
      const results = await invoke("search_metadata", { query, category: selectedCategory });
      resultsEl.innerHTML = "";
      if (results.length === 0) {
        statusEl.textContent = "Tidak ada hasil ditemukan.";
        return;
      }
      statusEl.textContent = `Ditemukan ${results.length} hasil:`;
      for (const item of results) {
        const row = document.createElement("div");
        row.className = "search-item";
        row.innerHTML = `
          <img src="${item.poster_url || ""}" alt="" />
          <div>
            <strong>${item.title}</strong>
            <div class="muted">${[item.year, item.rating ? `★ ${item.rating}` : null, item.studio].filter(Boolean).join(" • ")}</div>
          </div>
        `;
        row.onclick = () => {
          selectedMetadata = item;
          document.querySelectorAll(".search-item").forEach((el) => el.classList.remove("selected"));
          row.classList.add("selected");
          const preview = document.getElementById("selected-meta-preview");
          preview.textContent = `Dipilih: ${item.title} (${item.year || "-"})`;
          preview.classList.remove("hidden");
        };
        resultsEl.appendChild(row);
      }
    } catch (err) {
      statusEl.textContent = `Gagal mencari: ${err}`;
    }
  }, 450);
}

async function handleSaveMedia() {
  const videoPath = document.getElementById("video-path-input").value.trim();
  if (!videoPath) {
    alert("Pilih file video lokal terlebih dahulu.");
    return;
  }

  const fallbackTitle = document.getElementById("meta-search-input").value.trim() || "Video Lokal";
  const metadata = selectedMetadata || {
    external_id: `local-${Date.now()}`,
    source: "local",
    category: selectedCategory,
    title: fallbackTitle,
    original_title: null,
    year: null,
    rating: null,
    synopsis: "Ditambahkan secara offline.",
    genres: [],
    studio: null,
    total_episodes: null,
    poster_url: null,
    backdrop_url: null,
  };

  await invoke("add_local_media", {
    req: {
      metadata,
      video_path: videoPath,
      subtitle_path: document.getElementById("sub-path-input").value.trim() || null,
      season_number: parseInt(document.getElementById("season-input").value, 10) || 1,
      episode_number: parseInt(document.getElementById("episode-input").value, 10) || 1,
      episode_title: document.getElementById("ep-title-input").value.trim() || null,
    },
  });

  closeModal("add-modal");
  await refreshLibrary();
}

// --- Settings & GitHub Releases Auto-Updater ---
function populateSettingsForm() {
  const s = libraryData.settings || {};
  document.getElementById("tmdb-key-input").value = s.tmdb_api_key || "";
  document.getElementById("omdb-key-input").value = s.omdb_api_key || "";
  document.getElementById("github-repo-input").value = s.github_repo || "aditkurnia/Vlix";
}

async function handleSaveSettings() {
  const settings = {
    tmdb_api_key: document.getElementById("tmdb-key-input").value.trim(),
    omdb_api_key: document.getElementById("omdb-key-input").value.trim(),
    github_repo: document.getElementById("github-repo-input").value.trim() || "aditkurnia/Vlix",
  };
  await invoke("save_settings", { settings });
  await refreshLibrary();
  closeModal("settings-modal");
}

async function checkUpdatesSilently() {
  try {
    const info = await invoke("check_for_updates");
    if (info.has_update && info.apk_download_url) {
      pendingUpdateInfo = info;
      document.getElementById("update-title").textContent = `Versi ${info.latest_version} Tersedia!`;
      document.getElementById("update-subtitle").textContent = `Versi terinstal: ${info.current_version}`;
      document.getElementById("update-banner").classList.remove("hidden");
    }
  } catch (_) {}
}

async function checkUpdatesManually() {
  const statusEl = document.getElementById("updater-status-text");
  statusEl.textContent = "Mengecek GitHub Releases...";
  try {
    const info = await invoke("check_for_updates");
    if (info.has_update && info.apk_download_url) {
      pendingUpdateInfo = info;
      statusEl.textContent = `Ditemukan versi ${info.latest_version}! Memulai unduhan...`;
      await startApkUpdate();
    } else {
      statusEl.textContent = `Aplikasi sudah versi terbaru (${info.current_version}).`;
    }
  } catch (err) {
    statusEl.textContent = `Gagal mengecek pembaruan: ${err}`;
  }
}

async function startApkUpdate() {
  if (!pendingUpdateInfo || !pendingUpdateInfo.apk_download_url) return;
  openModal("settings-modal");
  try {
    const apkPath = await invoke("download_update_apk", {
      downloadUrl: pendingUpdateInfo.apk_download_url,
      fileName: pendingUpdateInfo.apk_file_name || "katsuoflix-update.apk",
    });
    document.getElementById("updater-status-text").textContent = "Unduhan selesai! Memicu instalasi Android...";
    if (window.AndroidApkBridge && typeof window.AndroidApkBridge.installApk === "function") {
      window.AndroidApkBridge.installApk(apkPath);
    } else {
      alert(`APK tersimpan di: ${apkPath}`);
    }
  } catch (err) {
    document.getElementById("updater-status-text").textContent = `Gagal mengunduh APK: ${err}`;
  }
}

window.addEventListener("DOMContentLoaded", init);
