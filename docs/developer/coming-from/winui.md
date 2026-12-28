<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Coming from WinUI

A window of controls, data that the controls show, and commands behind buttons will feel familiar. The new idea is that every change goes through a command, and there is no markup to bind to it.

Written for WinUI 3 in Windows App SDK 2.7, with C# and the MVVM Toolkit.

## What is called what

| WinUI | DukUI | To know |
| --- | --- | --- |
| `Application`, `Window` | `App` and `Window` | A `Window` holds one component |
| XAML and code-behind | `view` of a `Component` | Rust code only |
| `[ObservableProperty]` | Fields of the component | No change notices to raise |
| A view model that pages share | A `Model` held in a `Shared` | A model has commands of its own |
| `Grid`, `StackPanel` | `col!`, `row!`, `grid`, `split!` | `col!` stacks down, `row!` along |
| `Spacing`, `Padding`, `Margin` | `.spacing(..)`, `.padding(..)`, `Space` | Steps of a spacing grid |
| `TextBlock` | `text(..)` | Words come from `t!` or `Text::data` |
| `Button` | `button(command)` | The label comes from the command |
| `TextBox` | `text_field(value, make)` | Sends a command for each change |
| `ListView` | `list(items, row)` | Calls `row` for the rows in view |
| `ListView` with columns | `table(items, columns)` | DukUI has a table control |
| `NavigationView`, `TabView` | `nav_pane`, `tabs`, `pages` | The selection is in your state |
| `ContentDialog` | `.dialog(..)`, `task_dialog(..)` | Part of the view, not a call to await |
| `MenuBar`, `KeyboardAccelerator` | `menu!`, `#[command(shortcut = "..")]` | The key is written on the command |
| Your own undo stack | `cx.undo(inverse)` | DukUI keeps the stack |
| `async` and `await`, `Task.Run` | `cx.spawn(..)` | The result comes back as a command |
| `DispatcherQueueTimer` | `every`, `at` in `subscriptions` | Declared from state, not started |
| `ApplicationData` | `#[derive(Stored, Settings)]` | A typed struct, saved as TOML |
| `FileOpenPicker` | `FileRef`, `cx.choose_file(..)` | The answer comes back as a command |
| `StorageFile`, your own File menu | `App::documents`, `Document` | A window, a menu and saving for each file |
| `PrintManager`, `PrintDocument` | `cx.print(..)`, `pdf::write` | A view prints as it is, or your own pages |
| `.resw` files, `x:Uid` | Fluent files, `t!` | One `.ftl` file for each language |
| `AutomationProperties.Name` | `.accessible_name(..)` | A button is named by its command |
| XAML Hot Reload | `#[dukui::preview]`, `dukovo preview` | Builds again as you save |
| MSTest | `TestApp`, `dukovo test` | Finds by role and name, needs no display |
| MSIX | `dukovo pack` | Writes a signed `.dkv` file |

## The same app twice

A field with an Add button, where Enter adds too, a list of tasks that each
have a check box, and a line that counts what is left. Adding empty text does
nothing.

In WinUI, the markup and the code behind it:

```xml title="MainWindow.xaml"
<Window
    x:Class="Tasks.MainWindow"
    xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
    xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
    xmlns:local="using:Tasks"
    Title="Tasks">
    <Grid Padding="12" RowSpacing="8" RowDefinitions="Auto,*,Auto">
        <Grid ColumnDefinitions="*,Auto" ColumnSpacing="8">
            <TextBox PlaceholderText="New task" KeyDown="OnKeyDown"
                     Text="{x:Bind ViewModel.Draft, Mode=TwoWay,
                            UpdateSourceTrigger=PropertyChanged}"/>
            <Button Grid.Column="1" Content="Add" Command="{x:Bind ViewModel.AddCommand}"/>
        </Grid>
        <ListView Grid.Row="1" ItemsSource="{x:Bind ViewModel.Items}" SelectionMode="None">
            <ListView.ItemTemplate>
                <DataTemplate x:DataType="local:TaskItem">
                    <CheckBox Content="{x:Bind Title}" IsChecked="{x:Bind IsDone, Mode=TwoWay}"/>
                </DataTemplate>
            </ListView.ItemTemplate>
        </ListView>
        <TextBlock Grid.Row="2" Text="{x:Bind ViewModel.LeftText, Mode=OneWay}"/>
    </Grid>
</Window>
```

```csharp title="MainWindow.xaml.cs"
using System.Collections.ObjectModel;
using System.Linq;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace Tasks;

public partial class TaskItem : ObservableObject
{
    public TaskItem(string title) => Title = title;

    public string Title { get; }

    [ObservableProperty]
    public partial bool IsDone { get; set; }
}

public partial class TasksViewModel : ObservableObject
{
    public TasksViewModel() => Draft = "";

    public ObservableCollection<TaskItem> Items { get; } = new();

    [ObservableProperty]
    public partial string Draft { get; set; }

    public string LeftText => $"{Items.Count(item => !item.IsDone)} left";

    [RelayCommand]
    private void Add()
    {
        if (string.IsNullOrWhiteSpace(Draft)) return;
        var item = new TaskItem(Draft);
        item.PropertyChanged += (_, _) => OnPropertyChanged(nameof(LeftText));
        Items.Add(item);
        Draft = "";
        OnPropertyChanged(nameof(LeftText));
    }
}

public sealed partial class MainWindow : Window
{
    public TasksViewModel ViewModel { get; } = new();

    public MainWindow() => InitializeComponent();

    private void OnKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter) ViewModel.AddCommand.Execute(null);
    }
}
```

In DukUI:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:use}}

{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:app}}
```

Its words, in `i18n/en-US`:

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/coming-from.ftl:words}}
```

## What is different

**No two-way bindings.** There is no `Mode=TwoWay` and no `INotifyPropertyChanged`. A control shows a value and sends a command, `run` stores it, and DukUI calls `view` again.

**Every change is a command.** A button does not hold a closure that edits state. It names a variant of an enum, and `run` is the one place where state changes. The same command gives the label, the shortcut, the undo step and what a script or an AI client can call.

**`command_state` takes the place of `CanExecute`.** DukUI asks it, so there is nothing to raise when the answer changes. It gives a reason that the person sees.

**A list row reads as one thing.** A screen reader hears a row of `list` as a whole. For rows with controls of their own, such as the check boxes here, use a `table`, or a `col` when the items are few.

**The look belongs to the system.** There is no style sheet. Text takes a style by name, colors are named by purpose, and widgets follow the person's theme, contrast and text size.

**The app runs in a sandbox.** It lists the permissions it needs in `bundle.toml`, and the system asks the person, not the app. A file that the person picks in a chooser is a `FileRef` that the app may use; it needs no right to the whole disk.

**No markup.** The view is Rust, beside the state. To see it in one state, write a preview function, which `dukovo preview` shows and builds again as you save.

## Next

- [Forms](../../handbook/src/dukui-forms.md)
- [Windows and dialogs](../../handbook/src/dukui-windows.md)
- [`Component`](reference:Component) in the reference
