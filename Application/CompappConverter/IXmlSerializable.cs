// <copyright file="IXmlSerializable.cs" company="AAllard">License: http://www.gnu.org/licenses/gpl.html GPL version 3.</copyright>

namespace CompappConverter
{
    public interface IXmlSerializable
    {
        void OnDeserializationComplete();
    }
}