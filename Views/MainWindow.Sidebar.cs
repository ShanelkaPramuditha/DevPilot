using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Media.Animation;
using DevPilot.Navigation;
using DevPilot.Services.Wsl;

namespace DevPilot.Views;

/// <summary>
/// The collapsible sidebar. Its entries are built from the TabItems of the
/// page host (DistroTabs), so a new page only needs a new TabItem with
/// PageInfo.Glyph / PageInfo.Group / PageInfo.Subtitle set.
/// </summary>
public partial class MainWindow
{
    private const double SidebarExpandedWidth = 232;
    private const double SidebarCollapsedWidth = 54;

    /// <summary>Windows narrower than this collapse the sidebar to icons.</summary>
    private const double AutoCollapseWidth = 960;

    public static readonly DependencyProperty IsSidebarExpandedProperty = DependencyProperty.Register(
        nameof(IsSidebarExpanded), typeof(bool), typeof(MainWindow),
        new PropertyMetadata(true, (d, _) => ((MainWindow)d).OnSidebarStateChanged()));

    public static readonly DependencyProperty IsSidebarCollapsedProperty = DependencyProperty.Register(
        nameof(IsSidebarCollapsed), typeof(bool), typeof(MainWindow), new PropertyMetadata(false));

    private bool _syncingNav;

    /// <summary>Whether the sidebar shows names as well as icons. Changing it animates the sidebar.</summary>
    public bool IsSidebarExpanded
    {
        get => (bool)GetValue(IsSidebarExpandedProperty);
        set => SetValue(IsSidebarExpandedProperty, value);
    }

    /// <summary>The opposite of IsSidebarExpanded, for bindings that show things only when collapsed.</summary>
    public bool IsSidebarCollapsed
    {
        get => (bool)GetValue(IsSidebarCollapsedProperty);
        private set => SetValue(IsSidebarCollapsedProperty, value);
    }

    /// <summary>The user's choice; the window may still collapse it when narrow.</summary>
    private static bool PreferExpanded => !App.Preferences.SidebarCollapsed;

    /// <summary>WSL-wide actions, listed under the WSL pages.</summary>
    private List<NavItem> _wslNavActions = [];

    private void InitializeSidebar()
    {
        var items = DistroTabs.Items.OfType<TabItem>().Select(tab => new NavItem(tab)).ToList();

        _wslNavActions =
        [
            NavItem.ForAction("WSL Settings", "\uE713", "WSL", "Resource limits, networking and other settings shared by all distributions",
                () => WslSettings_Click(this, new RoutedEventArgs())),
        ];
        int afterWslPages = items.FindLastIndex(i => i.Group == "WSL") + 1;
        items.InsertRange(afterWslPages, _wslNavActions);
        UpdateNavActions();

        var view = new ListCollectionView(items);
        view.GroupDescriptions.Add(new PropertyGroupDescription(nameof(NavItem.Group)));
        NavList.ItemsSource = view;

        IsSidebarExpanded = PreferExpanded;
        Sidebar.Width = IsSidebarExpanded ? SidebarExpandedWidth : SidebarCollapsedWidth;
        SyncNavSelection();
    }

    private void SidebarToggle_Click(object sender, RoutedEventArgs e)
    {
        IsSidebarExpanded = !IsSidebarExpanded;
        App.Preferences.SidebarCollapsed = !IsSidebarExpanded;
        App.Preferences.Save();
    }

    private void Window_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (!e.WidthChanged)
        {
            return;
        }

        bool shouldExpand = PreferExpanded && e.NewSize.Width >= AutoCollapseWidth;
        if (shouldExpand != IsSidebarExpanded)
        {
            IsSidebarExpanded = shouldExpand;
        }
    }

    private void OnSidebarStateChanged()
    {
        IsSidebarCollapsed = !IsSidebarExpanded;
        if (SidebarToggle is null || Sidebar is null)
        {
            return;
        }

        SidebarToggle.ToolTip = IsSidebarExpanded ? "Collapse menu" : "Expand menu";

        var animation = new DoubleAnimation(IsSidebarExpanded ? SidebarExpandedWidth : SidebarCollapsedWidth, TimeSpan.FromMilliseconds(160))
        {
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
        };
        Sidebar.BeginAnimation(WidthProperty, animation);
    }

    private void NavList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_syncingNav || NavList.SelectedItem is not NavItem item)
        {
            return;
        }

        if (item.Action is { } action)
        {
            // An action, not a page: keep the current page selected and run it once the click is done.
            SyncNavSelection();
            Dispatcher.BeginInvoke(action);
        }
        else if (DistroTabs.SelectedItem != item.Tab)
        {
            DistroTabs.SelectedItem = item.Tab;
        }
    }

    private Version? _wslVersion;
    private Version? _latestWslVersion;
    private bool _checkingWslUpdate;

    /// <summary>
    /// Looks up the latest WSL once per run (GitHub limits anonymous requests). When that fails,
    /// for example offline, the next refresh or hourly check tries again.
    /// </summary>
    private async Task CheckForWslUpdateAsync()
    {
        if (_checkingWslUpdate || _latestWslVersion is not null)
        {
            return;
        }

        _checkingWslUpdate = true;
        _latestWslVersion = await WslUpdateCheck.GetLatestAsync();
        _checkingWslUpdate = false;
        ShowWslUpdateState();
    }

    /// <summary>A dot on the update button (and the collapsed status dot) when a newer WSL is out.</summary>
    private void ShowWslUpdateState()
    {
        bool available = _wslInstalled && WslUpdateCheck.IsUpdateAvailable(_wslVersion, _latestWslVersion);
        StatusUpdateBadge.Visibility = available ? Visibility.Visible : Visibility.Collapsed;
        StatusUpdateIcon.SetResourceReference(TextBlock.ForegroundProperty, available ? "Brush.AccentText" : "Brush.TextSecondary");
        StatusUpdateButton.ToolTip = available
            ? $"WSL {Short(_latestWslVersion!)} is available (you have {Short(_wslVersion!)}). Click to update."
            : _latestWslVersion is not null && _wslVersion is not null
                ? $"WSL is up to date ({Short(_wslVersion)}). Click to check again and update (wsl --update)."
                : "Update WSL (wsl --update)";
        StatusUpdateWslItem.Header = available ? $"_Update WSL to {Short(_latestWslVersion!)}..." : "_Update WSL...";

        static string Short(Version v) => v.Revision == 0 ? v.ToString(3) : v.ToString();
    }

    /// <summary>With the sidebar collapsed, the status dot opens Update WSL and Shut Down WSL.</summary>
    private void StatusCard_Click(object sender, RoutedEventArgs e)
    {
        WslStatusMenu.PlacementTarget = StatusDotButton;
        WslStatusMenu.IsOpen = true;
    }

    private void WslStatusMenu_Opened(object sender, RoutedEventArgs e)
    {
        StatusUpdateWslItem.IsEnabled = _wslInstalled && !_busy;
        StatusShutdownWslItem.IsEnabled = _wslInstalled && !_busy;
    }

    /// <summary>The WSL actions need WSL, and wait while another operation runs.</summary>
    private void UpdateNavActions()
    {
        foreach (var item in _wslNavActions)
        {
            item.IsEnabled = _wslInstalled && !_busy;
        }

        StatusUpdateButton.IsEnabled = _wslInstalled && !_busy;
        StatusShutdownButton.IsEnabled = _wslInstalled && !_busy;
    }

    /// <summary>Selects the sidebar entry of the current page (pages can also change from code or shortcuts).</summary>
    private void SyncNavSelection()
    {
        if (NavList?.ItemsSource is not ListCollectionView view)
        {
            return;
        }

        _syncingNav = true;
        NavList.SelectedItem = view.OfType<NavItem>().FirstOrDefault(i => i.Tab == DistroTabs.SelectedItem);
        _syncingNav = false;
    }
}
