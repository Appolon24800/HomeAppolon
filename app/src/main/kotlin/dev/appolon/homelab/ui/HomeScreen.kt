package dev.appolon.homelab.ui

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.ui.Alignment
import android.app.Activity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarColors
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.appolon.homelab.arr.ArrHost
import dev.appolon.homelab.arr.ArrIntegration
import dev.appolon.homelab.arr.core.ServerId
import dev.appolon.homelab.data.HomeUiState
import dev.appolon.homelab.data.Favorites
import dev.appolon.homelab.data.ServiceItem
import dev.appolon.homelab.data.PocketId
import dev.appolon.homelab.data.WebTarget
import dev.appolon.homelab.data.Search
import dev.appolon.homelab.ui.components.AccountAvatar
import dev.appolon.homelab.ui.components.AccountAvatarTinted
import dev.appolon.homelab.ui.components.DashboardOverview
import dev.appolon.homelab.ui.components.ErrorState
import dev.appolon.homelab.ui.components.GroupHeader
import dev.appolon.homelab.ui.components.LoadingState
import dev.appolon.homelab.ui.components.MessageBanner
import dev.appolon.homelab.ui.components.NoResults
import dev.appolon.homelab.ui.components.OfflineIndicator
import dev.appolon.homelab.ui.components.SearchTopBar
import dev.appolon.homelab.ui.components.ServiceRow
import dev.appolon.homelab.ui.components.homeTopBarInsets
import dev.appolon.homelab.ui.theme.HomelabTheme
import dev.appolon.homelab.ui.theme.ThemeSource
import dev.appolon.homelab.ui.theme.contrastOn
import dev.appolon.homelab.ui.theme.homerHeaderTextColor
import dev.appolon.homelab.ui.theme.parseHexColor
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun HomeScreen(
    externalUrl: String? = null,
    vm: HomeViewModel = viewModel(),
    externalRequestId: Long = 0L,
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val context = LocalContext.current

    var arrServer by remember { mutableStateOf<ServerId?>(null) }
    var arrOpen by remember { mutableStateOf(false) }
    var arrOpenGeneration by remember { mutableStateOf(0L) }
    var autoFailed by remember { mutableStateOf<Pair<String, dev.appolon.homelab.arr.core.AppType>?>(null) }
    // The arr link to reconnect once its web sign-in lands back on the service.
    var signInReturnUrl by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(state.webTarget) { if (state.webTarget == null) signInReturnUrl = null }

    // Arr notification channels and the arr data graph exist from the first
    // frame so a service tap resolves without a cold registry read.
    LaunchedEffect(Unit) { ArrIntegration.onAppStart(context) }

    // Native *arr screens: a service that maps to a configured server opens
    // the arr shell; every other URL keeps the WebView path unchanged.
    val arrScope = rememberCoroutineScope()
    // Auto-connect progress for arr links that have no server yet: the
    // headless WebView session recovers the API key, then native opens.
    var connectingTo by remember {
        mutableStateOf<Pair<String, dev.appolon.homelab.arr.core.AppType>?>(null)
    }
    // The in-flight auto-connect, so Back can cancel it mid-probe.
    var connectJob by remember { mutableStateOf<Job?>(null) }

    var connectGeneration by remember { mutableStateOf(0L) }
    val openService: (String, String?) -> Unit = { url, name ->
        connectJob?.cancel()
        val generation = ++connectGeneration
        autoFailed = null
        connectJob = arrScope.launch {
            val parsed = dev.appolon.homelab.arr.ArrLinkParser.parse(url)
            val appType = parsed?.appType
                ?: dev.appolon.homelab.arr.ArrLinkParser.appTypeForUrl(url)
            try {
                val id = if (parsed?.appType != null) {
                    connectingTo = parsed.baseUrl to parsed.appType
                    dev.appolon.homelab.arr.ArrAutoConnect.provision(
                        context, parsed.appType, parsed.baseUrl, parsed.apiKey,
                    ).also { if (it == null) autoFailed = parsed.baseUrl to parsed.appType }
                } else {
                    ArrIntegration.openFor(context, url) ?: if (appType != null) {
                        connectingTo = url to appType
                        when (val outcome = dev.appolon.homelab.arr.ArrAutoConnect.connect(context, url, appType)) {
                            is dev.appolon.homelab.arr.ArrAutoConnect.Outcome.Connected -> outcome.serverId
                            dev.appolon.homelab.arr.ArrAutoConnect.Outcome.NeedSetup -> {
                                autoFailed = url to appType
                                null
                            }
                        }
                    } else {
                        vm.openWeb(url, name)
                        null
                    }
                }
                if (id != null) {
                    arrServer = id
                    arrOpen = true
                    arrOpenGeneration++
                }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (_: Exception) {
                if (appType != null) autoFailed = (parsed?.baseUrl ?: url) to appType
                else vm.openWeb(url, name)
            } finally {
                if (generation == connectGeneration) connectingTo = null
            }
        }
    }

    // A service that needs PocketID goes through the native sign-in (its
    // passkey approval runs in the system browser), then reopens by itself.
    // Saved across activity recreation: the passkey approval runs in the
    // system browser, so the activity can be recreated while it waits.
    var resumeAfterLogin by rememberSaveable { mutableStateOf<String?>(null) }
    var authCheck by remember { mutableStateOf<Job?>(null) }
    val signInThenOpen: (String) -> Unit = { url ->
        resumeAfterLogin = url
        vm.closeWeb()
        vm.openLogin()
    }
    // Also keyed on accountUser: after a process death the stored session
    // returns to the cookie jar asynchronously, and accountUser is set once
    // it has. Until then the link stays saved here.
    LaunchedEffect(state.loginOpen, state.accountUser) {
        if (state.loginOpen) return@LaunchedEffect
        val url = resumeAfterLogin ?: return@LaunchedEffect
        if (PocketId.hasSession(state.accountUrl.ifBlank { PocketId.WELL_KNOWN_BASE_URL })) {
            resumeAfterLogin = null
            openService(url, null)
        }
    }

    // External links and dashboard taps share cancellation and progress state.
    LaunchedEffect(externalUrl, externalRequestId) {
        val root = dev.appolon.homelab.data.Homer.BASE_URL.trimEnd('/')
        if (!externalUrl.isNullOrBlank() && externalUrl.trimEnd('/') != root) {
            openService(externalUrl, null)
        }
    }

    // Status-bar icon contrast: the Homer top bar is a coloured (red/blue)
    // header, so light icons are needed regardless of system dark mode.
    val homerBarActive = state.themeSource == ThemeSource.HOMER && state.config?.colors != null
    DisposableEffect(homerBarActive) {
        val window = (context as? Activity)?.window
        if (window != null) {
            WindowCompat.getInsetsController(window, window.decorView)
                .isAppearanceLightStatusBars = !homerBarActive
        }
        onDispose {}
    }

    // Overlay transitions: forward in, back out — consistent durations.
    val enterMillis = 300
    val exitMillis = 240

    HomelabTheme(themeSource = state.themeSource, homerColors = state.config?.colors) {
        // Overlays stack: dashboard < account sheet < sign-in < in-app browser.
        // The list stays composed underneath so its scroll position survives.
        // Full-screen overlays animate: pages slide horizontally (forward in
        // from the right, back out to the right), the sign-in sheet slides up.
        Box(Modifier.fillMaxSize()) {
            HomeScreenBody(
                state = state,
                vm = vm,
                homerBarActive = homerBarActive,
                onServiceClick = openService,
                onOpenServers = {
                    connectJob?.cancel()
                    arrServer = null
                    arrOpen = true
                },
            )
            if (state.accountSheetOpen) {
                AccountSheet(state = state, vm = vm)
            }

            var lastLogin by remember { mutableStateOf(false) }
            androidx.compose.runtime.SideEffect {
                if (state.loginOpen) lastLogin = true
            }
            AnimatedVisibility(
                visible = state.loginOpen,
                enter = slideInVertically(tween(enterMillis)) { it } + fadeIn(tween(enterMillis)),
                exit = slideOutVertically(tween(exitMillis)) { it } + fadeOut(tween(exitMillis)),
            ) {
                if (lastLogin) LoginScreen(vm = vm)
            }

            // Remember the last target so the exit animation still has a page
            // to slide out once closeWeb() nulls the state.
            var lastWebTarget by remember { mutableStateOf<WebTarget?>(null) }
            androidx.compose.runtime.SideEffect {
                state.webTarget?.let { lastWebTarget = it }
            }
            AnimatedVisibility(
                visible = state.webTarget != null,
                enter = slideInHorizontally(tween(enterMillis)) { it } + fadeIn(tween(enterMillis)),
                exit = slideOutHorizontally(tween(exitMillis)) { it } + fadeOut(tween(exitMillis)),
            ) {
                lastWebTarget?.let { target ->
                    // Web fallback login: once a session cookie lands in the
                    // jar, adopt it as the active account and close the page.
                    if (target.webLogin) {
                        LaunchedEffect(target) {
                            while (true) {
                                if (PocketId.hasSession(state.accountUrl.ifBlank { PocketId.WELL_KNOWN_BASE_URL })) {
                                    vm.adoptWebLoginSession()
                                    kotlinx.coroutines.delay(800)
                                    vm.closeWeb()
                                    break
                                }
                                kotlinx.coroutines.delay(1_000)
                            }
                        }
                    }
                    WebScreen(
                        target = target,
                        onClose = vm::closeWeb,
                        authBaseUrl = state.accountUrl.ifBlank {
                            PocketId.WELL_KNOWN_BASE_URL
                        },
                        onSignedInToService = signInReturnUrl?.let { url ->
                            {
                                signInReturnUrl = null
                                vm.closeWeb()
                                openService(url, null)
                            }
                        },
                        onAuthPage = if (target.webLogin) null else {
                            {
                                if (authCheck?.isActive != true) {
                                    authCheck = arrScope.launch {
                                        val authUrl = state.accountUrl.ifBlank { PocketId.WELL_KNOWN_BASE_URL }
                                        if (PocketId.fetchUser(authUrl) == null && state.webTarget == target) {
                                            signInThenOpen(target.url)
                                        }
                                    }
                                }
                            }
                        },
                    )
                }
            }

            // Back on the arr overlays: an in-flight auto-connect cancels
            // its headless session, the failure card just dismisses. The
            // automatic-only flow stays; there is no manual key entry.
            BackHandler(enabled = connectingTo != null) { connectJob?.cancel() }
            BackHandler(enabled = autoFailed != null) { autoFailed = null }
            androidx.compose.animation.AnimatedVisibility(
                visible = connectingTo != null,
                enter = fadeIn(),
                exit = fadeOut(),
            ) {
                // A Surface, not a background modifier: it also sets the
                // content color, so text stays readable in dark theme.
                Surface(modifier = Modifier.fillMaxSize()) {
                    Box(contentAlignment = Alignment.Center) {
                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            CircularProgressIndicator()
                            Spacer(Modifier.height(16.dp))
                            Text(
                                text = connectingTo?.second?.displayName.orEmpty(),
                                style = MaterialTheme.typography.bodyLarge,
                            )
                        }
                    }
                }
            }
            androidx.compose.animation.AnimatedVisibility(
                visible = autoFailed != null,
                enter = fadeIn(),
                exit = fadeOut(),
            ) {
                Surface(modifier = Modifier.fillMaxSize()) {
                    Box(
                        modifier = Modifier.padding(24.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        val failed = autoFailed
                        val needsSignIn = remember(failed) {
                            failed != null && !PocketId.hasSession(
                                state.accountUrl.ifBlank { PocketId.WELL_KNOWN_BASE_URL },
                            )
                        }
                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            Text(
                                text = failed?.second?.displayName.orEmpty(),
                                style = MaterialTheme.typography.titleLarge,
                            )
                            Spacer(Modifier.height(8.dp))
                            Text(
                                text = if (needsSignIn) {
                                    "Sign in once and ${failed?.second?.displayName} will open here."
                                } else {
                                    "Could not sign in automatically. Unlock the web app once, then retry."
                                },
                                style = MaterialTheme.typography.bodyMedium,
                                textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                            )
                            Spacer(Modifier.height(16.dp))
                            Row {
                                androidx.compose.material3.OutlinedButton(onClick = {
                                    val target = failed
                                    autoFailed = null
                                    if (target != null) openService(target.first, null)
                                }) { Text("Retry") }
                                Spacer(Modifier.width(8.dp))
                                androidx.compose.material3.Button(onClick = {
                                    val target = failed
                                    autoFailed = null
                                    when {
                                        target == null -> Unit
                                        needsSignIn -> signInThenOpen(target.first)
                                        else -> {
                                            signInReturnUrl = target.first
                                            vm.openWeb(target.first, null)
                                        }
                                    }
                                }) { Text(if (needsSignIn) "Sign in" else "Open web version") }
                            }
                        }
                    }
                }
            }
            AnimatedVisibility(
                visible = arrOpen,
                enter = slideInHorizontally(tween(enterMillis)) { it } + fadeIn(tween(enterMillis)),
                exit = slideOutHorizontally(tween(exitMillis)) { it } + fadeOut(tween(exitMillis)),
            ) {
                ArrHost(
                    serverId = arrServer,
                    onExit = { arrOpen = false },
                    openGeneration = arrOpenGeneration,
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
private fun HomeScreenBody(
    state: HomeUiState,
    vm: HomeViewModel,
    homerBarActive: Boolean,
    onServiceClick: (String, String?) -> Unit,
    onOpenServers: () -> Unit,
) {
    val context = LocalContext.current

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> vm.onForeground()
                Lifecycle.Event.ON_STOP -> vm.onBackground()
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    Scaffold(
        topBar = {
            if (state.searching) {
                SearchTopBar(
                    query = state.query,
                    onQueryChange = vm::onQueryChange,
                    onClose = { vm.setSearching(false) },
                )
            } else {
                HomeTopBar(
                    state = state,
                    homerBarActive = homerBarActive,
                    onSearch = { vm.setSearching(true) },
                    onLink = { url, name -> vm.openWeb(url, name) },
                    onToggleTheme = vm::toggleTheme,
                    onOpenAccount = vm::openAccountSheet,
                    onOpenServers = onOpenServers,
                )
            }
        },
    ) { padding ->
        val config = state.config
        when {
            config == null && state.loading -> LoadingState()
            config == null -> ErrorState(onRetry = { vm.load() })
            else -> ServiceList(
                state = state,
                contentPadding = padding,
                onRefresh = { vm.load(showSpinner = true) },
                onServiceClick = onServiceClick,
                onToggleFavorite = vm::toggleFavorite,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun HomeTopBar(
    state: HomeUiState,
    homerBarActive: Boolean,
    onSearch: () -> Unit,
    onLink: (String, String?) -> Unit,
    onToggleTheme: () -> Unit,
    onOpenAccount: () -> Unit,
    modifier: Modifier = Modifier,
    onOpenServers: () -> Unit = {},
) {
    val homerColors = if (homerBarActive) state.config?.colors else null
    val accountLabel = state.activeAccount?.label
        ?: state.accountUser?.let { it.displayName ?: it.username }
    val avatarUrl = state.activeAccount?.let { PocketId.accountAvatarUrl(state.accountUrl, it.id) }
        ?: state.accountUser?.let { PocketId.accountAvatarUrl(state.accountUrl, it.id) }
    val darkTheme = isSystemInDarkTheme()
    // Parse the Homer palette once per theme flip; only plain functions run
    // inside remember (TopAppBarDefaults.topAppBarColors is composable).
    val defaultBarColors = TopAppBarDefaults.topAppBarColors()
    val fallbackPrimary = MaterialTheme.colorScheme.primary
    val homerBarPair = remember(homerColors, darkTheme) {
        homerColors?.let {
            val active = if (darkTheme) it.dark else it.light
            homerHeaderTextColor(active) to parseHexColor(active.highlightPrimary)
        }
    }
    val barColors: TopAppBarColors = if (homerBarPair != null) {
        val (header, primary) = homerBarPair
        TopAppBarDefaults.topAppBarColors(
            containerColor = primary ?: fallbackPrimary,
            titleContentColor = header,
            navigationIconContentColor = header,
            actionIconContentColor = header,
        )
    } else {
        defaultBarColors
    }

    val title = state.config?.title?.takeIf { it.isNotBlank() }
        ?: stringResource(dev.appolon.homelab.R.string.app_name)
    val subtitle = state.config?.subtitle?.takeIf { it.isNotBlank() }
    BoxWithConstraints(modifier) {
        val insets = homeTopBarInsets(maxWidth, title)
        TopAppBar(
            title = {
                Column(verticalArrangement = Arrangement.Center) {
                    Text(
                        text = title,
                        style = MaterialTheme.typography.titleLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    subtitle?.let {
                        Text(
                            text = it,
                            style = MaterialTheme.typography.labelMedium,
                            color = barColors.titleContentColor.copy(alpha = 0.72f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            },
            actions = {
                IconButton(onClick = onSearch) {
                    Icon(Icons.Filled.Search, contentDescription = "Search")
                }
                IconButton(onClick = onOpenAccount) {
                    if (homerColors != null) {
                        val header = homerHeaderTextColor(if (darkTheme) homerColors.dark else homerColors.light)
                        AccountAvatarTinted(
                            label = accountLabel,
                            foreground = header,
                            avatarUrl = avatarUrl,
                            size = 32.dp,
                        )
                    } else {
                        AccountAvatar(label = accountLabel, avatarUrl = avatarUrl, size = 32.dp)
                    }
                }
                var menuOpen by remember { mutableStateOf(false) }
                IconButton(onClick = { menuOpen = true }) {
                    Icon(Icons.Filled.MoreVert, contentDescription = "Links")
                }
                DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(dev.appolon.homelab.R.string.arr_manage_servers)) },
                        onClick = {
                            menuOpen = false
                            onOpenServers()
                        },
                    )
                    DropdownMenuItem(
                        text = {
                            Text(
                                if (state.themeSource == ThemeSource.HOMER) "Use phone theme"
                                else "Use Homer theme"
                            )
                        },
                        onClick = {
                            menuOpen = false
                            onToggleTheme()
                        },
                    )
                    state.config?.links.orEmpty().forEach { link ->
                        DropdownMenuItem(
                            text = { Text(link.name) },
                            onClick = {
                                menuOpen = false
                                onLink(link.url, link.name)
                            },
                        )
                    }
                }
            },
            colors = barColors,
            windowInsets = insets,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
internal fun ServiceList(
    state: HomeUiState,
    contentPadding: PaddingValues,
    onRefresh: () -> Unit,
    onServiceClick: (String, String?) -> Unit,
    onToggleFavorite: (ServiceItem) -> Unit = {},
    topSafeInsets: WindowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Top),
) {
    val config = state.config ?: return
    // Filtered outside LazyColumn: its content block has no composable scope,
    // and this way one recomposition computes sections once.
    val sections = remember(config, state.query) { Search.filterGroups(config.services, state.query) }
    val favorites = remember(config, state.favorites, state.query) {
        Favorites.items(config.services, state.favorites, state.query)
    }
    PullToRefreshBox(
        isRefreshing = state.refreshing,
        onRefresh = onRefresh,
        modifier = Modifier
            .fillMaxSize()
            .padding(contentPadding)
            .consumeWindowInsets(contentPadding)
            .windowInsetsPadding(topSafeInsets),
    ) {
        val listState = androidx.compose.foundation.lazy.rememberLazyListState()
        // The banner arrives after the first frame; LazyColumn keeps the
        // current first item anchored, so a prepended banner would land just
        // above the viewport. Reveal it when the user is still at the top.
        val hasMessage = state.message != null
        LaunchedEffect(hasMessage) {
            if (hasMessage && listState.firstVisibleItemIndex <= 1) listState.scrollToItem(0)
        }
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 12.dp),
        ) {
            state.message?.let { info ->
                item(key = "message") { MessageBanner(info) }
            }
            if (state.query.isEmpty() && state.offline) {
                item(key = "offline") { OfflineIndicator() }
            }
            if (state.query.isEmpty()) {
                item(key = "overview") {
                    DashboardOverview(
                        totalServices = config.services.sumOf { it.items.size },
                        favoriteCount = favorites.size,
                        offline = state.offline,
                    )
                }
            }

            fun addServiceGrid(
                keyPrefix: String,
                services: List<ServiceItem>,
                favorite: (ServiceItem) -> Boolean,
            ) {
                services.chunked(2).forEachIndexed { rowIndex, rowItems ->
                    item(key = "$keyPrefix::row::$rowIndex", contentType = "service_row") {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 5.dp),
                        ) {
                            rowItems.forEach { item ->
                                ServiceRow(
                                    item = item,
                                    favorite = favorite(item),
                                    onToggleFavorite = { onToggleFavorite(item) },
                                    onClick = { onServiceClick(item.url, item.name) },
                                    modifier = Modifier.weight(1f),
                                )
                            }
                            if (rowItems.size == 1) Spacer(Modifier.weight(1f))
                        }
                    }
                }
            }

            if (favorites.isNotEmpty()) {
                stickyHeader(key = "favorites_header", contentType = "group_header") {
                    GroupHeader("Favorites", favorites.size)
                }
                addServiceGrid(
                    keyPrefix = "favorites",
                    services = favorites,
                    favorite = { true },
                )
            }
            sections.forEach { (group, items) ->
                stickyHeader(
                    key = "header_${group.name}",
                    contentType = "group_header",
                ) { GroupHeader(group.name, items.size) }
                addServiceGrid(
                    keyPrefix = group.name,
                    services = items,
                    favorite = { Favorites.id(it) in state.favorites },
                )
            }
            if (sections.isEmpty() && state.query.isNotBlank()) {
                item(key = "no_results") { NoResults(state.query) }
            }
        }
    }
}
