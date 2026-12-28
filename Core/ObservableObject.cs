using System.ComponentModel;
using System.Runtime.CompilerServices;

namespace DevPilot.Core;

/// <summary>Base class for objects the UI binds to: tells WPF when a property changes.</summary>
public abstract class ObservableObject : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    /// <summary>Stores a new value and raises <see cref="PropertyChanged"/>, unless the value is the same.</summary>
    protected void SetField<T>(ref T field, T value, [CallerMemberName] string? propertyName = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
        {
            return;
        }

        field = value;
        OnPropertyChanged(propertyName);
    }

    /// <summary>Raises <see cref="PropertyChanged"/>; call it for computed properties that depend on a changed one.</summary>
    protected void OnPropertyChanged([CallerMemberName] string? propertyName = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));
}
