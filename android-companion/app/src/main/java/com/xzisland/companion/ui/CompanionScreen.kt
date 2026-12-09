package com.xzisland.companion.ui

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Bluetooth
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Cloud
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import com.xzisland.companion.CompanionApp
import com.xzisland.companion.capture.RelayEntrypoint
import com.xzisland.companion.capture.RelayForegroundService
import com.xzisland.companion.data.DeliveryRecord
import com.xzisland.companion.data.OtpFilter
import com.xzisland.companion.data.PairConfig
import com.xzisland.companion.data.PairingQrParser
import com.xzisland.companion.transport.BondedBtDevice
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private enum class CompanionTab(val label: String, val icon: ImageVector) {
    CONNECT("连接", Icons.Outlined.Wifi),
    PERMISSIONS("监听与防杀", Icons.Outlined.Shield),
    HISTORY("记录", Icons.Outlined.History),
}

@Composable
fun CompanionRootScreen() {
    val context = LocalContext.current
    val app = remember(context) { CompanionApp.from(context) }
    val config by app.configStore.state.collectAsState()
    val history by app.historyStore.records.collectAsState()

    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    val dark = isSystemInDarkTheme()
    val okColor = if (dark) XzPalette.OkDark else XzPalette.OkLight
    val warnColor = if (dark) XzPalette.WarnDark else XzPalette.WarnLight
    val errColor = if (dark) XzPalette.ErrDark else XzPalette.ErrLight

    var activeTab by remember { mutableIntStateOf(0) }
    var perms by remember { mutableStateOf(ColorOsHelper.inspectPermissions(context)) }
    var bondedDevices by remember { mutableStateOf(app.bluetoothClient.listBondedDevices()) }
    var busy by remember { mutableStateOf(false) }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                perms = ColorOsHelper.inspectPermissions(context)
                bondedDevices = app.bluetoothClient.listBondedDevices()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val permLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        perms = ColorOsHelper.inspectPermissions(context)
        bondedDevices = app.bluetoothClient.listBondedDevices()
    }

    val scanLauncher = rememberLauncherForActivityResult(ScanContract()) { result ->
        val raw = result.contents ?: return@rememberLauncherForActivityResult
        val parsed = PairingQrParser.parse(raw)
        if (parsed == null) {
            scope.launch { snackbar.showSnackbar("未能识别 XzIsland 配对二维码，请确认扫描的是设置页二维码") }
            return@rememberLauncherForActivityResult
        }
        val next = app.configStore.applyPairing(parsed)
        if (next.keepAliveEnabled) {
            RelayForegroundService.syncState(context, true)
        }
        scope.launch {
            snackbar.showSnackbar("配对成功：${parsed.host}:${parsed.port}")
            val discovered = app.wifiClient.discoverPc(parsed.port)
            if (discovered != null) {
                app.configStore.update { old ->
                    old.copy(
                        pcHost = discovered.host.ifBlank { old.pcHost },
                        tailscaleIp = discovered.tailscaleIp ?: old.tailscaleIp,
                    )
                }
            }
        }
    }

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            Surface(
                color = MaterialTheme.colorScheme.background,
                tonalElevation = 0.dp,
            ) {
                Column {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 20.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column {
                            Text(
                                text = "XzIsland 伴侣",
                                fontSize = 20.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = MaterialTheme.colorScheme.onBackground,
                            )
                            Text(
                                text = if (config.isPaired) {
                                    val hostText = config.pcHost.ifBlank { config.lanIp.ifBlank { "蓝牙直连" } }
                                    "已配对 · $hostText"
                                } else {
                                    "未配对 · 扫码即可完成三通道绑定"
                                },
                                fontSize = 12.sp,
                                fontFamily = FontFamily.Monospace,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        StatusDotBadge(
                            text = if (config.isPaired && perms.allCoreReady) "待命中" else if (config.isPaired) "缺权限" else "未配对",
                            dotColor = when {
                                config.isPaired && perms.allCoreReady -> okColor
                                config.isPaired -> warnColor
                                else -> MaterialTheme.colorScheme.onSurfaceVariant
                            },
                        )
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outline)
                }
            }
        },
        bottomBar = {
            Column {
                HorizontalDivider(color = MaterialTheme.colorScheme.outline)
                NavigationBar(
                    containerColor = MaterialTheme.colorScheme.background,
                    tonalElevation = 0.dp,
                ) {
                    CompanionTab.entries.forEachIndexed { index, tab ->
                        NavigationBarItem(
                            selected = activeTab == index,
                            onClick = { activeTab = index },
                            icon = { Icon(tab.icon, contentDescription = tab.label) },
                            label = { Text(tab.label, fontSize = 12.sp) },
                        )
                    }
                }
            }
        },
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
        ) {
            when (CompanionTab.entries[activeTab]) {
                CompanionTab.CONNECT -> ConnectDashboardTab(
                    config = config,
                    bondedDevices = bondedDevices,
                    busy = busy,
                    okColor = okColor,
                    warnColor = warnColor,
                    onScanQr = {
                        val opts = ScanOptions().apply {
                            setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                            setPrompt("对准电脑 XzIsland「通知与接力」二维码")
                            setBeepEnabled(false)
                            setOrientationLocked(true)
                            setCaptureActivity(PortraitCaptureActivity::class.java)
                        }
                        scanLauncher.launch(opts)
                    },
                    onManualPairApply = { rawUrl, lanIp, portStr, token ->
                        if (rawUrl.isNotBlank()) {
                            val parsed = PairingQrParser.parse(rawUrl)
                            if (parsed == null) {
                                scope.launch { snackbar.showSnackbar("配对链接格式无效，应含 #token=...") }
                            } else {
                                val next = app.configStore.applyPairing(parsed)
                                if (next.keepAliveEnabled) RelayForegroundService.syncState(context, true)
                                scope.launch { snackbar.showSnackbar("已解析配对：${parsed.host}:${parsed.port}") }
                            }
                        } else {
                            val port = portStr.toIntOrNull()?.coerceIn(1, 65535) ?: PairConfig.DEFAULT_PORT
                            val next = app.configStore.update {
                                it.copy(lanIp = lanIp.trim(), port = port, token = token.trim())
                            }
                            if (next.isPaired && next.keepAliveEnabled) {
                                RelayForegroundService.syncState(context, true)
                            }
                            scope.launch { snackbar.showSnackbar("已保存连接参数") }
                        }
                    },
                    onDiscoverPc = {
                        scope.launch {
                            busy = true
                            val found = app.wifiClient.discoverPc(config.port)
                            busy = false
                            if (found != null) {
                                app.configStore.update { old ->
                                    old.copy(
                                        lanIp = found.ip,
                                        port = found.port,
                                        pcHost = found.host.ifBlank { old.pcHost },
                                        tailscaleIp = found.tailscaleIp ?: old.tailscaleIp,
                                    )
                                }
                                snackbar.showSnackbar("已发现电脑 ${found.host.ifBlank { found.ip }} (${found.ip})")
                            } else {
                                snackbar.showSnackbar("未收到局域网 UDP 响应；若开启全局代理，请直接走蓝牙 RFCOMM")
                            }
                        }
                    },
                    onToggleBluetooth = { enabled ->
                        app.configStore.update { it.copy(bluetoothEnabled = enabled) }
                        if (enabled && !perms.bluetoothGranted && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                            permLauncher.launch(arrayOf(Manifest.permission.BLUETOOTH_CONNECT))
                        }
                    },
                    onSelectBluetoothDevice = { dev ->
                        app.configStore.update { it.copy(pcBtMac = dev.address, pcBtName = dev.name) }
                        scope.launch { snackbar.showSnackbar("已绑定蓝牙电脑：${dev.name}") }
                    },
                    onRefreshBluetooth = {
                        bondedDevices = app.bluetoothClient.listBondedDevices()
                        if (bondedDevices.isEmpty()) {
                            ColorOsHelper.openBluetoothSettings(context)
                        }
                    },
                    onSaveFallback = { tsIp, relayUrl ->
                        app.configStore.update {
                            it.copy(tailscaleIp = tsIp.trim(), relayUrl = relayUrl.trim())
                        }
                        scope.launch { snackbar.showSnackbar("已更新跨网兜底配置") }
                    },
                    onTestRelayHealth = { url ->
                        scope.launch {
                            busy = true
                            val res = app.httpsRelayClient.checkHttpsRelayHealth(url, config.token)
                            busy = false
                            snackbar.showSnackbar(
                                if (res.isSuccess) "HTTPS 中继连通正常"
                                else "中继检查失败：${res.exceptionOrNull()?.message ?: "无法连接"}",
                            )
                        }
                    },
                    onSendTestOtp = {
                        scope.launch {
                            busy = true
                            val outcome = RelayEntrypoint.sendTestOtp(context)
                            busy = false
                            snackbar.showSnackbar(
                                if (outcome.success) "测试已送达 [${outcome.channel.label}]"
                                else "投递失败：${outcome.detail}",
                            )
                        }
                    },
                )

                CompanionTab.PERMISSIONS -> PermissionsAndCaptureTab(
                    config = config,
                    perms = perms,
                    okColor = okColor,
                    warnColor = warnColor,
                    onUpdateConfig = { transform ->
                        val next = app.configStore.update(transform)
                        RelayForegroundService.syncState(context, next.isPaired && next.keepAliveEnabled)
                    },
                    onRequestRuntimePerms = { list ->
                        permLauncher.launch(list.toTypedArray())
                    },
                )

                CompanionTab.HISTORY -> HistoryTab(
                    records = history,
                    okColor = okColor,
                    errColor = errColor,
                    busy = busy,
                    onRetry = { rec ->
                        scope.launch {
                            busy = true
                            val outcome = RelayEntrypoint.retryRecord(context, rec)
                            busy = false
                            snackbar.showSnackbar(
                                if (outcome.success) "重发成功 [${outcome.channel.label}]"
                                else "重发失败：${outcome.detail}",
                            )
                        }
                    },
                    onClear = { app.historyStore.clear() },
                )
            }
        }
    }
}

@Composable
private fun ConnectDashboardTab(
    config: PairConfig,
    bondedDevices: List<BondedBtDevice>,
    busy: Boolean,
    okColor: Color,
    warnColor: Color,
    onScanQr: () -> Unit,
    onManualPairApply: (rawUrl: String, lanIp: String, port: String, token: String) -> Unit,
    onDiscoverPc: () -> Unit,
    onToggleBluetooth: (Boolean) -> Unit,
    onSelectBluetoothDevice: (BondedBtDevice) -> Unit,
    onRefreshBluetooth: () -> Unit,
    onSaveFallback: (tailscaleIp: String, relayUrl: String) -> Unit,
    onTestRelayHealth: (String) -> Unit,
    onSendTestOtp: () -> Unit,
) {
    var showManualPair by remember { mutableStateOf(false) }
    var showBtPicker by remember { mutableStateOf(false) }
    var showFallbackEdit by remember { mutableStateOf(false) }

    var rawQrInput by remember { mutableStateOf("") }
    var lanIpInput by remember(config.lanIp) { mutableStateOf(config.lanIp) }
    var portInput by remember(config.port) { mutableStateOf(config.port.toString()) }
    var tokenInput by remember(config.token) { mutableStateOf(config.token) }
    var tsInput by remember(config.tailscaleIp) { mutableStateOf(config.tailscaleIp) }
    var relayInput by remember(config.relayUrl) { mutableStateOf(config.relayUrl) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // 1. 配对主卡
        MinimalCard {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text("扫码配对电脑", fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                    Spacer(Modifier.height(3.dp))
                    Text(
                        text = if (config.isPaired) {
                            "LAN ${config.lanIp.ifBlank { "--" }}:${config.port} · Token 已加密保存"
                        } else {
                            "打开电脑 XzIsland「通知与接力」扫描二维码"
                        },
                        fontSize = 12.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Button(
                    onClick = onScanQr,
                    modifier = Modifier.weight(1f),
                    shape = RoundedCornerShape(10.dp),
                    contentPadding = PaddingValues(vertical = 11.dp),
                ) {
                    Icon(Icons.Outlined.QrCodeScanner, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("扫码配对")
                }
                OutlinedButton(
                    onClick = { showManualPair = !showManualPair },
                    shape = RoundedCornerShape(10.dp),
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 11.dp),
                ) {
                    Icon(Icons.Outlined.Tune, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(4.dp))
                    Text(if (showManualPair) "收起" else "手动")
                }
            }

            AnimatedVisibility(visible = showManualPair) {
                Column(
                    modifier = Modifier.padding(top = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    HorizontalDivider(color = MaterialTheme.colorScheme.outline)
                    OutlinedTextField(
                        value = rawQrInput,
                        onValueChange = { rawQrInput = it },
                        label = { Text("粘贴完整配对链接 (http://...#token=...)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = lanIpInput,
                            onValueChange = { lanIpInput = it },
                            label = { Text("局域网 IP") },
                            singleLine = true,
                            modifier = Modifier.weight(1.5f),
                        )
                        OutlinedTextField(
                            value = portInput,
                            onValueChange = { portInput = it },
                            label = { Text("端口") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    OutlinedTextField(
                        value = tokenInput,
                        onValueChange = { tokenInput = it },
                        label = { Text("配对令牌 Token") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(
                        onClick = {
                            onManualPairApply(rawQrInput, lanIpInput, portInput, tokenInput)
                            rawQrInput = ""
                            showManualPair = false
                        },
                        modifier = Modifier.align(Alignment.End),
                        shape = RoundedCornerShape(8.dp),
                    ) {
                        Text("保存配对")
                    }
                }
            }
        }

        // 2. 三通道容灾矩阵
        MinimalCard {
            Text("三通道防代理容灾链路", fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
            Spacer(Modifier.height(10.dp))

            // 通道 1：物理 Wi-Fi
            ChannelRow(
                icon = Icons.Outlined.Wifi,
                title = "通道 1 · 物理 Wi-Fi 局域网",
                subtitle = if (config.lanIp.isNotBlank()) "${config.lanIp}:${config.port} (优先直连)" else "扫码或点击 UDP 发现",
                active = config.lanIp.isNotBlank(),
                okColor = okColor,
                warnColor = warnColor,
                trailing = {
                    TextButton(onClick = onDiscoverPc, enabled = !busy) {
                        Icon(Icons.Outlined.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("发现", fontSize = 12.sp)
                    }
                },
            )
            HorizontalDivider(
                modifier = Modifier.padding(vertical = 8.dp),
                color = MaterialTheme.colorScheme.outline,
            )

            // 通道 2：蓝牙 RFCOMM
            ChannelRow(
                icon = Icons.Outlined.Bluetooth,
                title = "通道 2 · 蓝牙 RFCOMM（免疫全局代理）",
                subtitle = when {
                    !config.bluetoothEnabled -> "已关闭"
                    config.pcBtName.isNotBlank() -> "${config.pcBtName} (${config.pcBtMac})"
                    else -> "开启状态 · 点击绑定已配对 Windows 电脑"
                },
                active = config.bluetoothEnabled && config.pcBtMac.isNotBlank(),
                okColor = okColor,
                warnColor = warnColor,
                trailing = {
                    Switch(
                        checked = config.bluetoothEnabled,
                        onCheckedChange = onToggleBluetooth,
                    )
                },
            )
            if (config.bluetoothEnabled) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(
                        onClick = {
                            onRefreshBluetooth()
                            showBtPicker = !showBtPicker
                        },
                        shape = RoundedCornerShape(8.dp),
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    ) {
                        Text(
                            if (config.pcBtName.isNotBlank()) "切换电脑" else "选择已配对电脑",
                            fontSize = 12.sp,
                        )
                    }
                }
                AnimatedVisibility(visible = showBtPicker) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (bondedDevices.isEmpty()) {
                            Text(
                                text = "未读到已配对蓝牙设备，请先在系统蓝牙中与电脑配对并授予蓝牙权限。",
                                fontSize = 12.sp,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        } else {
                            bondedDevices.forEach { dev ->
                                val selected = dev.address.equals(config.pcBtMac, ignoreCase = true)
                                Surface(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(RoundedCornerShape(8.dp))
                                        .clickable {
                                            onSelectBluetoothDevice(dev)
                                            showBtPicker = false
                                        },
                                    color = if (selected) MaterialTheme.colorScheme.surfaceVariant else Color.Transparent,
                                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Row(
                                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 9.dp),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Column {
                                            Text(dev.name, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                            Text(
                                                dev.address,
                                                fontSize = 11.sp,
                                                fontFamily = FontFamily.Monospace,
                                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            )
                                        }
                                        if (selected) {
                                            Icon(Icons.Outlined.CheckCircle, contentDescription = null, tint = okColor, modifier = Modifier.size(18.dp))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            HorizontalDivider(
                modifier = Modifier.padding(vertical = 8.dp),
                color = MaterialTheme.colorScheme.outline,
            )

            // 通道 3：Tailscale / HTTPS 中继
            ChannelRow(
                icon = Icons.Outlined.Cloud,
                title = "通道 3 · Tailscale / HTTPS 跨网中继",
                subtitle = when {
                    config.tailscaleIp.isNotBlank() && config.relayUrl.isNotBlank() ->
                        "TS ${config.tailscaleIp} + 自定义 HTTPS 中继"
                    config.tailscaleIp.isNotBlank() -> "Tailscale ${config.tailscaleIp}:${config.port}"
                    config.relayUrl.isNotBlank() -> config.relayUrl
                    else -> "可选 · 外出 5G 流量兜底"
                },
                active = config.tailscaleIp.isNotBlank() || config.relayUrl.isNotBlank(),
                okColor = okColor,
                warnColor = MaterialTheme.colorScheme.onSurfaceVariant,
                trailing = {
                    TextButton(onClick = { showFallbackEdit = !showFallbackEdit }) {
                        Text(if (showFallbackEdit) "收起" else "配置", fontSize = 12.sp)
                    }
                },
            )
            AnimatedVisibility(visible = showFallbackEdit) {
                Column(
                    modifier = Modifier.padding(top = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = tsInput,
                        onValueChange = { tsInput = it },
                        label = { Text("Tailscale IP (如 100.88.x.x)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = relayInput,
                        onValueChange = { relayInput = it },
                        label = { Text("自定义中继网址 (必须 https://)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.End,
                    ) {
                        if (relayInput.isNotBlank()) {
                            TextButton(
                                onClick = { onTestRelayHealth(relayInput) },
                                enabled = !busy,
                            ) {
                                Text("测试中继")
                            }
                        }
                        Button(
                            onClick = {
                                onSaveFallback(tsInput, relayInput)
                                showFallbackEdit = false
                            },
                            shape = RoundedCornerShape(8.dp),
                        ) {
                            Text("保存")
                        }
                    }
                }
            }
        }

        // 3. 一键实测
        Button(
            onClick = onSendTestOtp,
            enabled = !busy && config.isPaired,
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(12.dp),
            contentPadding = PaddingValues(vertical = 13.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = MaterialTheme.colorScheme.primary,
                contentColor = MaterialTheme.colorScheme.onPrimary,
            ),
        ) {
            Icon(Icons.AutoMirrored.Outlined.Send, contentDescription = null, modifier = Modifier.size(18.dp))
            Spacer(Modifier.width(8.dp))
            Text(if (busy) "正在经三通道投递..." else "发送测试验证码到电脑灵动岛")
        }
    }
}

@Composable
private fun PermissionsAndCaptureTab(
    config: PairConfig,
    perms: PermissionSnapshot,
    okColor: Color,
    warnColor: Color,
    onUpdateConfig: ((PairConfig) -> PairConfig) -> Unit,
    onRequestRuntimePerms: (List<String>) -> Unit,
) {
    val context = LocalContext.current
    val isColorOs = remember { ColorOsHelper.isColorOsFamily() }
    var showAppPicker by remember { mutableStateOf(false) }
    var installedApps by remember { mutableStateOf<List<InstalledAppItem>>(emptyList()) }
    var searchQuery by remember { mutableStateOf("") }

    LaunchedEffect(showAppPicker) {
        if (showAppPicker && installedApps.isEmpty()) {
            installedApps = ColorOsHelper.loadLaunchableApps(context)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // 1. 监听与过滤策略
        MinimalCard {
            Text("监听引擎与隐私过滤", fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
            Spacer(Modifier.height(6.dp))
            ToggleRow(
                title = "短信广播监听 (SMS_RECEIVED)",
                subtitle = "毫秒级捕获短信与多段长短信",
                checked = config.smsCaptureEnabled,
                onCheckedChange = { v -> onUpdateConfig { it.copy(smsCaptureEnabled = v) } },
            )
            HorizontalDivider(color = MaterialTheme.colorScheme.outline)
            ToggleRow(
                title = "通知栏兜底与白名单转发",
                subtitle = "自动兜底 ColorOS 短信通知，并支持已选第三方 App",
                checked = config.notificationCaptureEnabled,
                onCheckedChange = { v -> onUpdateConfig { it.copy(notificationCaptureEnabled = v) } },
            )
            HorizontalDivider(color = MaterialTheme.colorScheme.outline)
            ToggleRow(
                title = "仅转发含验证码 / 验证链接",
                subtitle = "开启后在手机端过滤广告营销短信，只同步验证码与确认链接",
                checked = config.otpOnlyFilter,
                onCheckedChange = { v -> onUpdateConfig { it.copy(otpOnlyFilter = v) } },
            )
            HorizontalDivider(color = MaterialTheme.colorScheme.outline)
            ToggleRow(
                title = "前台静默保活服务",
                subtitle = "保持常驻透明状态通知，防止息屏后台被清理",
                checked = config.keepAliveEnabled,
                onCheckedChange = { v -> onUpdateConfig { it.copy(keepAliveEnabled = v) } },
            )
        }

        // 2. 白名单 App 选择器
        MinimalCard {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text("第三方 App 白名单", fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                    Text(
                        text = "已勾选 ${config.whitelistedPackages.size} 个应用（微信 / QQ / 银行 / 邮箱等）",
                        fontSize = 12.sp,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                TextButton(onClick = { showAppPicker = !showAppPicker }) {
                    Text(if (showAppPicker) "收起" else "选择应用")
                }
            }
            AnimatedVisibility(visible = showAppPicker) {
                Column(modifier = Modifier.padding(top = 8.dp)) {
                    OutlinedTextField(
                        value = searchQuery,
                        onValueChange = { searchQuery = it },
                        label = { Text("搜索应用名称或包名") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(8.dp))
                    val filtered = remember(installedApps, searchQuery) {
                        val q = searchQuery.trim().lowercase()
                        if (q.isEmpty()) installedApps
                        else installedApps.filter {
                            it.label.lowercase().contains(q) || it.packageName.lowercase().contains(q)
                        }
                    }
                    LazyColumn(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(max = 240.dp),
                    ) {
                        items(filtered, key = { it.packageName }) { item ->
                            val checked = item.packageName in config.whitelistedPackages
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable {
                                        onUpdateConfig { old ->
                                            val nextSet = if (checked) {
                                                old.whitelistedPackages - item.packageName
                                            } else {
                                                old.whitelistedPackages + item.packageName
                                            }
                                            old.copy(whitelistedPackages = nextSet)
                                        }
                                    }
                                    .padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(
                                    checked = checked,
                                    onCheckedChange = null,
                                )
                                Spacer(Modifier.width(8.dp))
                                Column {
                                    Text(item.label, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        item.packageName,
                                        fontSize = 11.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. ColorOS (OPPO / 一加 / 真我) 专属权限与受限设置向导
        MinimalCard {
            Text(
                text = if (isColorOs) "ColorOS（OPPO / 一加 / 真我）权限与防杀向导" else "权限与后台防杀检查清单",
                fontWeight = FontWeight.SemiBold,
                fontSize = 14.sp,
            )
            Spacer(Modifier.height(4.dp))
            Text(
                text = "若侧载安装后「通知使用权」开关呈灰色受限：先点下方「应用详情」→ 右上角 ⋮ →「允许受限设置」，再返回开启通知使用权。",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(10.dp))

            PermissionCheckRow(
                title = "接收短信权限",
                granted = perms.smsGranted,
                okColor = okColor,
                warnColor = warnColor,
                actionLabel = "授权",
                onAction = { onRequestRuntimePerms(listOf(Manifest.permission.RECEIVE_SMS)) },
            )
            PermissionCheckRow(
                title = "蓝牙连接权限（免代理通道核心）",
                granted = perms.bluetoothGranted,
                okColor = okColor,
                warnColor = warnColor,
                actionLabel = "授权",
                onAction = {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                        onRequestRuntimePerms(listOf(Manifest.permission.BLUETOOTH_CONNECT))
                    }
                },
            )
            PermissionCheckRow(
                title = "通知权限（前台保活需要）",
                granted = perms.postNotificationsGranted,
                okColor = okColor,
                warnColor = warnColor,
                actionLabel = "授权",
                onAction = {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        onRequestRuntimePerms(listOf(Manifest.permission.POST_NOTIFICATIONS))
                    }
                },
            )
            PermissionCheckRow(
                title = "通知使用权（短信兜底 + 白名单 App）",
                granted = perms.notificationListenerGranted,
                okColor = okColor,
                warnColor = warnColor,
                actionLabel = "去开启",
                onAction = { ColorOsHelper.openNotificationListenerSettings(context) },
            )
            PermissionCheckRow(
                title = "忽略电池优化（允许完全后台行为）",
                granted = perms.batteryIgnored,
                okColor = okColor,
                warnColor = warnColor,
                actionLabel = "去设置",
                onAction = { ColorOsHelper.requestIgnoreBatteryOptimizations(context) },
            )

            Spacer(Modifier.height(10.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedButton(
                    onClick = { ColorOsHelper.openAppDetails(context) },
                    modifier = Modifier.weight(1f),
                    shape = RoundedCornerShape(8.dp),
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                ) {
                    Text("应用详情(受限设置)", fontSize = 12.sp, maxLines = 1)
                }
                OutlinedButton(
                    onClick = { ColorOsHelper.openColorOsAutoStart(context) },
                    modifier = Modifier.weight(1f),
                    shape = RoundedCornerShape(8.dp),
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                ) {
                    Text("自启动管理", fontSize = 12.sp, maxLines = 1)
                }
            }
        }
    }
}

@Composable
private fun HistoryTab(
    records: List<DeliveryRecord>,
    okColor: Color,
    errColor: Color,
    busy: Boolean,
    onRetry: (DeliveryRecord) -> Unit,
    onClear: () -> Unit,
) {
    val timeFmt = remember { SimpleDateFormat("HH:mm:ss", Locale.getDefault()) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "最近同步记录 (${records.size})",
                fontWeight = FontWeight.SemiBold,
                fontSize = 14.sp,
            )
            if (records.isNotEmpty()) {
                IconButton(onClick = onClear) {
                    Icon(Icons.Outlined.DeleteOutline, contentDescription = "清空记录", modifier = Modifier.size(19.dp))
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        if (records.isEmpty()) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(
                    text = "暂无同步记录 · 首页可发送测试验证码",
                    fontSize = 13.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                items(records, key = { it.id }) { rec ->
                    val codeHint = remember(rec.body) { OtpFilter.extractCodePreview(rec.body) }
                    MinimalCard {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                modifier = Modifier.weight(1f),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(7.dp)
                                        .clip(CircleShape)
                                        .background(if (rec.success) okColor else errColor),
                                )
                                Text(
                                    text = rec.sender,
                                    fontWeight = FontWeight.Medium,
                                    fontSize = 13.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Surface(
                                    shape = RoundedCornerShape(6.dp),
                                    color = MaterialTheme.colorScheme.surfaceVariant,
                                ) {
                                    Text(
                                        text = rec.channel,
                                        fontSize = 11.sp,
                                        fontFamily = FontFamily.Monospace,
                                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                                    )
                                }
                                Text(
                                    text = timeFmt.format(Date(rec.timestampMs)),
                                    fontSize = 11.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        Spacer(Modifier.height(6.dp))
                        Text(
                            text = rec.body,
                            fontSize = 12.sp,
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.height(6.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = if (codeHint != null) "验证码 $codeHint · ${rec.detail}" else rec.detail,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                color = if (rec.success) MaterialTheme.colorScheme.onSurfaceVariant else errColor,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            if (!rec.success) {
                                TextButton(
                                    onClick = { onRetry(rec) },
                                    enabled = !busy,
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                                ) {
                                    Text("重发", fontSize = 12.sp)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MinimalCard(content: @Composable () -> Unit) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(14.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            content()
        }
    }
}

@Composable
private fun StatusDotBadge(text: String, dotColor: Color) {
    Surface(
        shape = RoundedCornerShape(999.dp),
        color = MaterialTheme.colorScheme.surfaceVariant,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(7.dp)
                    .clip(CircleShape)
                    .background(dotColor),
            )
            Text(text = text, fontSize = 12.sp, fontWeight = FontWeight.Medium)
        }
    }
}

@Composable
private fun ChannelRow(
    icon: ImageVector,
    title: String,
    subtitle: String,
    active: Boolean,
    okColor: Color,
    warnColor: Color,
    trailing: @Composable () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(34.dp)
                .clip(RoundedCornerShape(9.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, modifier = Modifier.size(18.dp))
        }
        Spacer(Modifier.width(10.dp))
        Column(modifier = Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    modifier = Modifier
                        .size(6.dp)
                        .clip(CircleShape)
                        .background(if (active) okColor else warnColor),
                )
                Spacer(Modifier.width(6.dp))
                Text(title, fontSize = 13.sp, fontWeight = FontWeight.Medium)
            }
            Text(
                text = subtitle,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        trailing()
    }
}

@Composable
private fun ToggleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(title, fontSize = 13.sp, fontWeight = FontWeight.Medium)
            Text(
                text = subtitle,
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.width(8.dp))
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}

@Composable
private fun PermissionCheckRow(
    title: String,
    granted: Boolean,
    okColor: Color,
    warnColor: Color,
    actionLabel: String,
    onAction: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.weight(1f),
        ) {
            Box(
                modifier = Modifier
                    .size(7.dp)
                    .clip(CircleShape)
                    .background(if (granted) okColor else warnColor),
            )
            Spacer(Modifier.width(8.dp))
            Text(title, fontSize = 13.sp)
        }
        if (granted) {
            Text("已就绪", fontSize = 12.sp, color = okColor, fontWeight = FontWeight.Medium)
        } else {
            TextButton(
                onClick = onAction,
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
            ) {
                Text(actionLabel, fontSize = 12.sp)
            }
        }
    }
}
