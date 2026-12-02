package org.textamp.mobile

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build

internal fun updateLauncherIcon(context: Context, theme: String) {
    val manager = context.packageManager
    val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(context.packageName)
    val activities = manager.queryIntentActivities(launcher, PackageManager.MATCH_DISABLED_COMPONENTS)
        .map { ComponentName(context.packageName, it.activityInfo.name) }
    val desiredName = context.packageName + ".Launcher_" + theme.replace('-', '_')
    val desired = activities.find { it.className == desiredName }
        ?: activities.find { it.className.endsWith(".Launcher_system") } ?: return
    val enabled = manager.queryIntentActivities(launcher, 0).map { ComponentName(context.packageName, it.activityInfo.name) }
    if (enabled == listOf(desired)) return
    val changes = buildList {
        if (desired !in enabled) add(desired to PackageManager.COMPONENT_ENABLED_STATE_ENABLED)
        for (other in enabled) if (other != desired) add(other to PackageManager.COMPONENT_ENABLED_STATE_DISABLED)
    }
    val flags = PackageManager.DONT_KILL_APP
    if (Build.VERSION.SDK_INT >= 33) {
        manager.setComponentEnabledSettings(changes.map { (component, state) -> PackageManager.ComponentEnabledSetting(component, state, flags) })
    } else {
        for ((component, state) in changes) manager.setComponentEnabledSetting(component, state, flags)
    }
}
